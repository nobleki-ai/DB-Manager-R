//! SQL Server access with a built-in network driver (no SQL Server ODBC driver needed on the PC).
use crate::db::{QueryResult, MAX_ROWS};
use futures_util::TryStreamExt;
use tiberius::{Client, Config, ColumnData, ColumnType, QueryItem, Row};
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;

/// Build the connection text used by this module.
pub fn connection_string(server: &str, database: &str, windows_auth: bool, user: &str, password: &str, trust: bool) -> Result<String, String> {
    let server = server.trim();
    if server.contains('\\') {
        return Err("Named instances (host\\instance) are not supported by the built-in driver. Use host,port instead, e.g. localhost,1433.".into());
    }
    let (host, port) = match server.split_once(',') {
        Some((h, p)) => (h.trim(), p.trim()),
        None => (server, "1433"),
    };
    let mut cs = format!("server=tcp:{host},{port};Encrypt=true;");
    if !database.trim().is_empty() {
        cs += &format!("database={};", database.trim());
    }
    if windows_auth {
        cs += "IntegratedSecurity=true;";
    } else {
        cs += &format!("user id={user};password={{{password}}};");
    }
    if trust {
        cs += "TrustServerCertificate=true;";
    }
    Ok(cs)
}

fn kind_of(t: ColumnType) -> u8 {
    use ColumnType::*;
    match t {
        Bit | Bitn | Int1 | Int2 | Int4 | Int8 | Intn | Decimaln | Numericn => 1,
        BigVarChar | BigChar | NVarchar | NChar => 0,
        _ => 2,
    }
}

fn cell(row: &Row, i: usize, ct: ColumnType) -> String {
    use ColumnType::*;
    match ct {
        Datetime | Datetime4 | Datetimen | Datetime2 => {
            return match row.try_get::<chrono::NaiveDateTime, _>(i) {
                Ok(Some(v)) => v.to_string(),
                Ok(None) => "NULL".into(),
                Err(e) => format!("<{e}>"),
            }
        }
        Daten => {
            return match row.try_get::<chrono::NaiveDate, _>(i) {
                Ok(Some(v)) => v.to_string(),
                _ => "NULL".into(),
            }
        }
        Timen => {
            return match row.try_get::<chrono::NaiveTime, _>(i) {
                Ok(Some(v)) => v.to_string(),
                _ => "NULL".into(),
            }
        }
        DatetimeOffsetn => {
            return match row.try_get::<chrono::DateTime<chrono::Utc>, _>(i) {
                Ok(Some(v)) => v.to_string(),
                _ => "NULL".into(),
            }
        }
        _ => {}
    }
    let Some((_, d)) = row.cells().nth(i) else { return "NULL".into() };
    fn o<T: ToString>(v: &Option<T>) -> String {
        v.as_ref().map(|x| x.to_string()).unwrap_or_else(|| "NULL".into())
    }
    match d {
        ColumnData::U8(v) => o(v),
        ColumnData::I16(v) => o(v),
        ColumnData::I32(v) => o(v),
        ColumnData::I64(v) => o(v),
        ColumnData::F32(v) => o(v),
        ColumnData::F64(v) => o(v),
        ColumnData::Bit(v) => o(v),
        ColumnData::String(v) => v.as_ref().map(|x| x.to_string()).unwrap_or_else(|| "NULL".into()),
        ColumnData::Guid(v) => o(v),
        ColumnData::Numeric(v) => o(v),
        ColumnData::Binary(v) => v.as_ref().map(|b| format!("<binary {} bytes>", b.len())).unwrap_or_else(|| "NULL".into()),
        other => format!("{other:?}"),
    }
}

async fn run_async(cs: &str, sql: &str) -> Result<QueryResult, String> {
    let config = Config::from_ado_string(cs).map_err(|e| e.to_string())?;
    let tcp = TcpStream::connect(config.get_addr()).await.map_err(|e| format!("Cannot reach the server: {e}"))?;
    tcp.set_nodelay(true).ok();
    let mut client = Client::connect(config, tcp.compat_write()).await.map_err(|e| e.to_string())?;
    let mut stream = client.simple_query(sql).await.map_err(|e| e.to_string())?;
    let mut cols: Vec<String> = vec![];
    let mut types: Vec<ColumnType> = vec![];
    let mut rows: Vec<Vec<String>> = vec![];
    let mut sets = 0;
    while let Some(item) = stream.try_next().await.map_err(|e| e.to_string())? {
        match item {
            QueryItem::Metadata(m) => {
                sets += 1;
                if sets == 1 {
                    cols = m.columns().iter().map(|c| c.name().to_string()).collect();
                    types = m.columns().iter().map(|c| c.column_type()).collect();
                }
            }
            QueryItem::Row(r) => {
                if sets == 1 && rows.len() < MAX_ROWS {
                    rows.push((0..types.len()).map(|i| cell(&r, i, types[i])).collect());
                }
            }
        }
    }
    if sets == 0 {
        return Ok(QueryResult { message: "Statement executed.".into(), ..Default::default() });
    }
    let kinds = types.iter().map(|t| kind_of(*t)).collect();
    let message = format!("{} row(s).", rows.len());
    Ok(QueryResult { cols, rows, message, kinds })
}

pub fn run_cancellable(cs: &str, sql: &str, cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Result<QueryResult, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(std::time::Duration::from_secs(60), run_async(cs, sql)) => result.map_err(|_| "SQL Server query timed out after 60 seconds; verify server state before retrying a write.".to_string())?,
            _ = async { while !cancelled.load(std::sync::atomic::Ordering::Relaxed) { tokio::time::sleep(std::time::Duration::from_millis(50)).await; } } => Err("Cancellation requested; SQL Server connection closed. Check server state before retrying writes.".into()),
        }
    })
}

pub fn run(cs: &str, sql: &str) -> Result<QueryResult, String> {
    run_cancellable(cs, sql, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)))
}

pub fn list_tables(cs: &str) -> Result<Vec<String>, String> {
    let r = run(cs, "SELECT TABLE_NAME FROM INFORMATION_SCHEMA.TABLES ORDER BY TABLE_NAME")?;
    Ok(r.rows.into_iter().filter_map(|mut r| if r.is_empty() { None } else { Some(r.remove(0)) }).collect())
}

/// SQL Server: the estimated plan as text (SET SHOWPLAN_TEXT) without running the query.
pub fn plan_text(cs: &str, sql: &str) -> Result<Vec<String>, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let config = Config::from_ado_string(cs).map_err(|e| e.to_string())?;
        let tcp = TcpStream::connect(config.get_addr()).await.map_err(|e| format!("Cannot reach the server: {e}"))?;
        tcp.set_nodelay(true).ok();
        let mut client = Client::connect(config, tcp.compat_write()).await.map_err(|e| e.to_string())?;
        client.simple_query("SET SHOWPLAN_TEXT ON").await.map_err(|e| e.to_string())?.into_results().await.map_err(|e| e.to_string())?;
        let sets = client.simple_query(sql).await.map_err(|e| e.to_string())?.into_results().await.map_err(|e| e.to_string())?;
        let mut out = vec![];
        for set in sets {
            for row in set {
                if let Some(t) = row.get::<&str, _>(0) {
                    for l in t.lines() { out.push(l.to_string()); }
                }
            }
        }
        let _ = client.simple_query("SET SHOWPLAN_TEXT OFF").await;
        Ok(out)
    })
}