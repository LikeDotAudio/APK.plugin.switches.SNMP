// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! A tiny HTTP/1.1 server — enough for the gateway, and no dependency.
//!
//! std has a TCP listener and no HTTP, so this is the missing 100 lines: read
//! the request line and headers, read a `Content-Length` body, hand the route a
//! [`Request`], write the [`Response`] back. One thread per connection, which
//! is right for a single-operator switch console, not a public server.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

/// A parsed request.
pub struct Request {
    pub method: String,
    /// Path without the query string.
    pub path: String,
    /// Decoded query parameters.
    pub query: BTreeMap<String, String>,
    pub body: String,
}

/// A response to write.
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Response {
    pub fn json(status: u16, body: impl Into<String>) -> Response {
        Response {
            status,
            content_type: "application/json".into(),
            body: body.into().into_bytes(),
        }
    }
    pub fn text(status: u16, body: impl Into<String>) -> Response {
        Response {
            status,
            content_type: "text/plain; charset=utf-8".into(),
            body: body.into().into_bytes(),
        }
    }
    pub fn html(body: impl Into<String>) -> Response {
        Response {
            status: 200,
            content_type: "text/html; charset=utf-8".into(),
            body: body.into().into_bytes(),
        }
    }
    pub fn asset(content_type: &str, body: &'static str) -> Response {
        Response {
            status: 200,
            content_type: content_type.into(),
            body: body.as_bytes().to_vec(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        _ => "OK",
    }
}

/// Serve forever, dispatching each request through `handler`.
pub fn serve<F>(addr: &str, handler: F) -> std::io::Result<()>
where
    F: Fn(&Request) -> Response + Send + Sync + 'static,
{
    let listener = TcpListener::bind(addr)?;
    let handler = std::sync::Arc::new(handler);
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let handler = handler.clone();
        std::thread::spawn(move || {
            let _ = handle(stream, &*handler);
        });
    }
    Ok(())
}

fn handle<F>(stream: TcpStream, handler: &F) -> std::io::Result<()>
where
    F: Fn(&Request) -> Response,
{
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();

    // headers
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    // body
    let mut body = String::new();
    if content_length > 0 {
        let mut buf = vec![0u8; content_length];
        reader.read_exact(&mut buf)?;
        body = String::from_utf8_lossy(&buf).to_string();
    }

    let (path, query) = split_target(&target);
    let req = Request {
        method,
        path,
        query,
        body,
    };
    let resp = handler(&req);

    let mut out = stream;
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        resp.status,
        reason(resp.status),
        resp.content_type,
        resp.body.len()
    );
    out.write_all(head.as_bytes())?;
    out.write_all(&resp.body)?;
    out.flush()?;
    Ok(())
}

fn split_target(target: &str) -> (String, BTreeMap<String, String>) {
    match target.split_once('?') {
        None => (target.to_string(), BTreeMap::new()),
        Some((path, qs)) => {
            let mut q = BTreeMap::new();
            for pair in qs.split('&') {
                if pair.is_empty() {
                    continue;
                }
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                q.insert(url_decode(k), url_decode(v));
            }
            (path.to_string(), q)
        }
    }
}

/// Percent-decoding, plus `+` → space, enough for query strings and form posts.
pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = hex(b[i + 1]);
                let l = hex(b[i + 2]);
                if let (Some(h), Some(l)) = (h, l) {
                    out.push(h << 4 | l);
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// A minimal reader for a flat `{"k":"v",...}` JSON object — the gateway's POST
/// bodies. Not a general JSON parser; values are taken as strings.
pub fn parse_flat_json(body: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    let read_string = |bytes: &[u8], i: &mut usize| -> Option<String> {
        while *i < bytes.len() && bytes[*i] != b'"' {
            *i += 1;
        }
        if *i >= bytes.len() {
            return None;
        }
        *i += 1; // opening quote
        let mut s = String::new();
        while *i < bytes.len() && bytes[*i] != b'"' {
            if bytes[*i] == b'\\' && *i + 1 < bytes.len() {
                *i += 1;
                s.push(bytes[*i] as char);
            } else {
                s.push(bytes[*i] as char);
            }
            *i += 1;
        }
        *i += 1; // closing quote
        Some(s)
    };
    while i < bytes.len() {
        // key
        while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'}' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'}' {
            break;
        }
        let Some(key) = read_string(bytes, &mut i) else { break };
        // colon
        while i < bytes.len() && bytes[i] != b':' {
            i += 1;
        }
        i += 1;
        // value: string, or bareword/number to the next , or }
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        let val = if i < bytes.len() && bytes[i] == b'"' {
            read_string(bytes, &mut i).unwrap_or_default()
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b',' && bytes[i] != b'}' {
                i += 1;
            }
            body[start..i].trim().to_string()
        };
        map.insert(key, val);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_and_url_decode() {
        let (p, q) = split_target("/api/get?oid=1.3.6.1.2.1.1.5.0&host=44.44.44.155");
        assert_eq!(p, "/api/get");
        assert_eq!(q.get("oid").unwrap(), "1.3.6.1.2.1.1.5.0");
        assert_eq!(url_decode("a%20b+c"), "a b c");
    }

    #[test]
    fn flat_json_reads_string_and_number_values() {
        let m = parse_flat_json(r#"{"oid":"1.3.6.1","widget":"toggle","value":1}"#);
        assert_eq!(m.get("oid").unwrap(), "1.3.6.1");
        assert_eq!(m.get("widget").unwrap(), "toggle");
        assert_eq!(m.get("value").unwrap(), "1");
    }
}
