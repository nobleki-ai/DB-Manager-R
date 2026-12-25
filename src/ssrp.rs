//! SQL Server named instances: ask the SQL Server Browser service (UDP 1434, SSRP) for the instance's TCP port.
use std::net::{ToSocketAddrs, UdpSocket};
use std::time::Duration;

/// "host\INSTANCE" -> (host, INSTANCE)
pub fn split_instance(server: &str) -> Option<(&str, &str)> {
    let (h, i) = server.trim().split_once('\\')?;
    let (h, i) = (h.trim(), i.trim());
    if h.is_empty() || i.is_empty() { None } else { Some((h, i)) }
}

/// CLNT_UCAST_INST: 0x04, the instance name, a zero byte.
pub fn request(instance: &str) -> Vec<u8> {
    let mut v = vec![0x04];
    v.extend_from_slice(instance.as_bytes());
    v.push(0);
    v
}

/// SVR_RESP: 0x05, a 16-bit length, then "ServerName;HOST;InstanceName;NAME;IsClustered;No;Version;15.0.2000.5;tcp;49670;;".
pub fn parse_response(resp: &[u8], instance: &str) -> Result<u16, String> {
    if resp.len() < 3 || resp[0] != 0x05 { return Err("The SQL Server Browser gave an answer that is not understood.".into()); }
    let len = u16::from_le_bytes([resp[1], resp[2]]) as usize;
    let body = &resp[3..resp.len().min(3 + len)];
    let text = String::from_utf8_lossy(body);
    let parts: Vec<&str> = text.split(';').collect();
    let mut known = false;
    let mut found = false;
    let mut i = 0;
    while i + 1 < parts.len() {
        match parts[i] {
            "ServerName" => found = false,
            "InstanceName" => {
                found = parts[i + 1].eq_ignore_ascii_case(instance);
                known |= found;
            }
            "tcp" if found => {
                return parts[i + 1].trim().parse::<u16>().map_err(|_| format!("The SQL Server Browser reported an unusable TCP port for {instance}."));
            }
            _ => {}
        }
        i += 1;
    }
    if !known {
        return Err(format!("The SQL Server Browser does not know an instance named {instance} on that computer."));
    }
    Err(format!("The instance {instance} does not listen on TCP/IP. Enable TCP/IP for it in SQL Server Configuration Manager."))
}

/// Ask the Browser service on `host` (2 seconds).
pub fn resolve_port(host: &str, instance: &str) -> Result<u16, String> {
    let hint = format!("The SQL Server Browser did not answer for {host}\\{instance}: start the SQL Server Browser service (UDP 1434 must be reachable) or enter host,port.");
    let addr = (host, 1434).to_socket_addrs().map_err(|e| format!("Cannot find the computer {host}: {e}"))?.next().ok_or_else(|| format!("Cannot find the computer {host}."))?;
    let sock = UdpSocket::bind(if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
    sock.send_to(&request(instance), addr).map_err(|_| hint.clone())?;
    let mut buf = vec![0u8; 4096];
    let n = sock.recv(&mut buf).map_err(|_| hint)?;
    parse_response(&buf[..n], instance)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(text: &str) -> Vec<u8> {
        let mut v = vec![0x05];
        v.extend_from_slice(&(text.len() as u16).to_le_bytes());
        v.extend_from_slice(text.as_bytes());
        v
    }

    #[test]
    fn splits_host_and_instance() {
        assert_eq!(split_instance("PC01\\SQLEXPRESS"), Some(("PC01", "SQLEXPRESS")));
        assert_eq!(split_instance(" .\\DEV "), Some((".", "DEV")));
        assert_eq!(split_instance("host,1433"), None);
        assert_eq!(split_instance("host\\"), None);
        assert_eq!(split_instance("\\x"), None);
    }

    #[test]
    fn the_request_is_ucast_inst() {
        assert_eq!(request("SQLEXPRESS"), b"\x04SQLEXPRESS\x00".to_vec());
    }

    #[test]
    fn parses_a_single_instance_answer() {
        let p = packet("ServerName;PC01;InstanceName;SQLEXPRESS;IsClustered;No;Version;15.0.2000.5;tcp;49670;np;\\\\PC01\\pipe\\MSSQL$SQLEXPRESS\\sql\\query;;");
        assert_eq!(parse_response(&p, "SQLEXPRESS"), Ok(49670));
        assert_eq!(parse_response(&p, "sqlexpress"), Ok(49670));
    }

    #[test]
    fn picks_the_right_instance_from_several() {
        let p = packet("ServerName;PC01;InstanceName;MSSQLSERVER;IsClustered;No;Version;16.0.1000.6;tcp;1433;;ServerName;PC01;InstanceName;DEV;IsClustered;No;Version;16.0.1000.6;tcp;51234;np;\\\\PC01\\pipe\\x;;");
        assert_eq!(parse_response(&p, "DEV"), Ok(51234));
        assert_eq!(parse_response(&p, "MSSQLSERVER"), Ok(1433));
    }

    #[test]
    fn explains_the_failures() {
        let no_tcp = packet("ServerName;PC01;InstanceName;DEV;IsClustered;No;Version;16.0;np;\\\\PC01\\pipe\\x;;");
        assert!(parse_response(&no_tcp, "DEV").unwrap_err().contains("TCP/IP"));
        let other = packet("ServerName;PC01;InstanceName;OTHER;IsClustered;No;Version;16.0;tcp;1500;;");
        assert!(parse_response(&other, "DEV").unwrap_err().contains("does not know an instance named DEV"));
        assert!(parse_response(b"\x05", "DEV").unwrap_err().contains("not understood"));
        assert!(parse_response(b"\x07\x00\x00", "DEV").unwrap_err().contains("not understood"));
        let bad = packet("ServerName;PC01;InstanceName;DEV;tcp;notaport;;");
        assert!(parse_response(&bad, "DEV").unwrap_err().contains("unusable"));
    }
}
