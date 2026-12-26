use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::mailbox::ApiError;

const MAX_HEADER_BYTES: usize = 8 * 1024;
const HEADER_DEADLINE: Duration = Duration::from_secs(1);
const HEADER_END: &[u8] = b"\r\n\r\n";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) path: String,
    pub(super) parameters: Vec<(String, String)>,
}

pub(super) fn read_request(reader: &mut impl Read) -> Result<Request, ApiError> {
    let header = read_header(reader)?;
    let header =
        std::str::from_utf8(&header).map_err(|_| ApiError::bad_request("Cabeçalho não é UTF-8"))?;
    let mut lines = header.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) = (
        request_line.next(),
        request_line.next(),
        request_line.next(),
        request_line.next(),
    ) else {
        return Err(ApiError::bad_request("Linha de requisição inválida"));
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Err(ApiError::bad_request("Linha de requisição inválida"));
    }
    if method != "GET" {
        return Err(ApiError::new(405, "Apenas GET é aceito"));
    }
    let host = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim());
    if !host.is_some_and(is_local_host) {
        return Err(ApiError::new(403, "Host não permitido"));
    }

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut parameters = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        parameters.push((decode(name, true)?, decode(value, true)?));
    }
    Ok(Request {
        path: decode(path, false)?,
        parameters,
    })
}

pub(super) fn write_response(writer: &mut impl Write, status: u16, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        reason_phrase(status),
        body.len()
    );
    writer.write_all(response.as_bytes())?;
    writer.flush()
}

fn read_header(reader: &mut impl Read) -> Result<Vec<u8>, ApiError> {
    let deadline = Instant::now() + HEADER_DEADLINE;
    let mut header = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) => return Err(ApiError::bad_request("Requisição incompleta")),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => 0,
            Err(_) => return Err(ApiError::bad_request("Requisição incompleta")),
        };
        header.extend_from_slice(&chunk[..count]);
        let end = header
            .windows(HEADER_END.len())
            .position(|window| window == HEADER_END);
        if end.map_or(header.len(), |position| position + HEADER_END.len()) > MAX_HEADER_BYTES {
            return Err(ApiError::new(431, "Cabeçalho acima de 8 KiB"));
        }
        if let Some(position) = end {
            header.truncate(position);
            return Ok(header);
        }
        if Instant::now() >= deadline {
            return Err(ApiError::bad_request("Requisição incompleta"));
        }
    }
}

fn is_local_host(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

fn decode(text: &str, plus_as_space: bool) -> Result<String, ApiError> {
    let invalid = || ApiError::bad_request(format!("Codificação inválida em '{text}'"));
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        match byte {
            b'%' => {
                let high = bytes.next().and_then(hex_value).ok_or_else(invalid)?;
                let low = bytes.next().and_then(hex_value).ok_or_else(invalid)?;
                decoded.push(high * 16 + low);
            }
            b'+' if plus_as_space => decoded.push(b' '),
            _ => decoded.push(byte),
        }
    }
    String::from_utf8(decoded).map_err(|_| invalid())
}

fn hex_value(digit: u8) -> Option<u8> {
    char::from(digit).to_digit(16).map(|value| value as u8)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(text: &str) -> Result<Request, ApiError> {
        read_request(&mut text.as_bytes())
    }

    fn status_of(text: &str) -> u16 {
        parse(text).expect_err("esperado erro").status
    }

    #[test]
    fn decodes_path_and_parameters() {
        let request = parse(
            "GET /api/structures?name=core%3Aoak+tree&tag=a%2Bb&limit=0 HTTP/1.1\r\nHost: localhost:8690\r\n\r\n",
        )
        .expect("requisição válida");
        assert_eq!(request.path, "/api/structures");
        assert_eq!(
            request.parameters,
            vec![
                ("name".to_owned(), "core:oak tree".to_owned()),
                ("tag".to_owned(), "a+b".to_owned()),
                ("limit".to_owned(), "0".to_owned()),
            ]
        );
    }

    #[test]
    fn rejects_bad_encoding() {
        assert_eq!(
            status_of("GET /?a=%G1 HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            400
        );
        assert_eq!(
            status_of("GET /?a=%2 HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            400
        );
    }

    #[test]
    fn rejects_other_methods() {
        assert_eq!(status_of("POST / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"), 405);
    }

    #[test]
    fn rejects_foreign_or_missing_host() {
        assert_eq!(
            status_of("GET / HTTP/1.1\r\nHost: example.com\r\n\r\n"),
            403
        );
        assert_eq!(
            status_of("GET / HTTP/1.1\r\nHost: localhost.example.com:80\r\n\r\n"),
            403
        );
        assert_eq!(status_of("GET / HTTP/1.1\r\n\r\n"), 403);
    }

    #[test]
    fn rejects_header_above_limit() {
        let long = "a".repeat(MAX_HEADER_BYTES);
        assert_eq!(
            status_of(&format!(
                "GET / HTTP/1.1\r\nHost: localhost\r\nX-Long: {long}\r\n\r\n"
            )),
            431
        );
    }

    #[test]
    fn rejects_truncated_request() {
        assert_eq!(status_of("GET / HTTP/1.1\r\nHost: localhost\r\n"), 400);
        assert_eq!(status_of(""), 400);
    }

    #[test]
    fn writes_json_response_with_length() {
        let mut output = Vec::new();
        write_response(&mut output, 404, &json!({ "error": "não" })).expect("escrita");
        let text = String::from_utf8(output).expect("utf-8");
        assert!(text.starts_with("HTTP/1.1 404 Not Found\r\n"));
        assert!(text.contains("Content-Length: 16\r\n"));
        assert!(text.contains("Connection: close\r\n"));
        assert!(!text.contains("Access-Control"));
        assert!(text.ends_with("\r\n\r\n{\"error\":\"não\"}"));
    }
}
