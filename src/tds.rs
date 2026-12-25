//! SQL Server access with a built-in network driver (no SQL Server ODBC driver needed on the PC).
use crate::db::{QueryResult, MAX_ROWS};
use futures_util::TryStreamExt;
use tiberius::{Client, Config, ColumnData, ColumnType, QueryItem, Row};
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;

/// Build the connection text used by this module.
pub fn connection_string(server: &str, database: &str, windows_auth: bool, user: &str, password: &str, trust: bool) -> Result<String, String> {
    let server = server.trim();
    let resolved;
    let (host, port) = if let Some((h, inst)) = crate::ssrp::split_instance(server) {
        // a named instance: the SQL Server Browser tells which TCP port it listens on
        resolved = crate::ssrp::resolve_port(h, inst)?.to_string();
        (h, resolved.as_str())
    } else if server.contains('\\') {
        return Err("Write a named instance as host\\INSTANCE (both parts), or use host,port.".into());
    } else {
        match server.split_once(',') {
            Some((h, p)) => (h.trim(), p.trim()),
            None => (server, "1433"),
        }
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

pub(crate) fn kind_of(t: ColumnType) -> u8 {
    use ColumnType::*;
    match t {
        Bit | Bitn | Int1 | Int2 | Int4 | Int8 | Intn | Decimaln | Numericn => 1,
        BigVarChar | BigChar | NVarchar | NChar => 0,
        _ => 2,
    }
}

pub(crate) fn cell(row: &Row, i: usize, ct: ColumnType) -> String {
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

pub(crate) type TdsClient = Client<tokio_util::compat::Compat<TcpStream>>;

pub(crate) async fn connect(cs: &str) -> Result<TdsClient, String> {
    let mut config = Config::from_ado_string(cs).map_err(|e| e.to_string())?;
    config.command_timeout(None);
    let tcp = TcpStream::connect(config.get_addr()).await.map_err(|e| format!("Cannot reach the server: {e}"))?;
    tcp.set_nodelay(true).ok();
    Client::connect(config, tcp.compat_write()).await.map_err(|e| e.to_string())
}

async fn run_async(cs: &str, sql: &str) -> Result<QueryResult, String> {
    let mut client = connect(cs).await?;
    exec_on(&mut client, sql).await
}

pub(crate) async fn exec_on(client: &mut TdsClient, sql: &str) -> Result<QueryResult, String> {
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
                } else if sets == 1 { break; } // display cap reached: stop reading, the connection is closed when we return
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
        let mut config = Config::from_ado_string(cs).map_err(|e| e.to_string())?;
        config.command_timeout(None);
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
async fn stream_async(cs: &str, sql: &str, params: &[String], head: crate::fetch::Head<'_>, row: crate::fetch::RowFn<'_>) -> Result<(), String> {
    let mut config = Config::from_ado_string(cs).map_err(|e| e.to_string())?;
    config.command_timeout(None);
    let tcp = TcpStream::connect(config.get_addr()).await.map_err(|e| format!("Cannot reach the server: {e}"))?;
    tcp.set_nodelay(true).ok();
    let mut client = Client::connect(config, tcp.compat_write()).await.map_err(|e| e.to_string())?;
    let refs: Vec<&dyn tiberius::ToSql> = params.iter().map(|p| p as &dyn tiberius::ToSql).collect();
    let mut stream = client.query(sql, &refs).await.map_err(|e| e.to_string())?;
    let mut types: Vec<ColumnType> = vec![];
    let mut sets = 0;
    while let Some(item) = stream.try_next().await.map_err(|e| e.to_string())? {
        match item {
            QueryItem::Metadata(m) => {
                sets += 1;
                if sets == 1 {
                    let cols: Vec<String> = m.columns().iter().map(|c| c.name().to_string()).collect();
                    types = m.columns().iter().map(|c| c.column_type()).collect();
                    head(&cols);
                }
            }
            QueryItem::Row(r) => {
                if sets == 1 {
                    let v: Vec<String> = (0..types.len()).map(|i| cell(&r, i, types[i])).collect();
                    if !row(&v) { break; }
                } else { break; }
            }
        }
    }
    Ok(())
}

/// Stream rows of a parameterised read query; dropping the connection ends the stream early.
pub fn stream(cs: &str, sql: &str, params: &[String], cancelled: &std::sync::atomic::AtomicBool, head: crate::fetch::Head<'_>, row: crate::fetch::RowFn<'_>) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(std::time::Duration::from_secs(6 * 3600), stream_async(cs, sql, params, head, row)) => result.map_err(|_| "SQL Server read timed out.".to_string())?,
            _ = async { while !cancelled.load(std::sync::atomic::Ordering::Relaxed) { tokio::time::sleep(std::time::Duration::from_millis(50)).await; } } => Err(crate::fetch::CANCELLED.into()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::connection_string;

    #[test]
    fn host_port_and_defaults() {
        assert_eq!(connection_string("db1,1444", "Sales", false, "sa", "p;w", false).unwrap(), "server=tcp:db1,1444;Encrypt=true;database=Sales;user id=sa;password={p;w};");
        assert!(connection_string("db1", "", false, "u", "p", true).unwrap().starts_with("server=tcp:db1,1433;"));
        assert!(connection_string("db1", "", false, "u", "p", true).unwrap().ends_with("TrustServerCertificate=true;"));
    }

    #[test]
    fn windows_login_sends_no_user_or_password() {
        let cs = connection_string("db1,1433", "", true, "ignored", "secret", false).unwrap();
        assert!(cs.contains("IntegratedSecurity=true;") && !cs.contains("secret") && !cs.contains("user id"));
    }

    #[test]
    fn a_half_written_instance_is_explained() {
        assert!(connection_string("host\\", "", true, "", "", false).unwrap_err().contains("host\\INSTANCE"));
    }
}
