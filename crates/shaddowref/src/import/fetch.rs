//! Downloading images from URLs. Blocking; call from a worker thread.

use std::time::Duration;

/// Upper bound for a downloaded image.
pub const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;

const USER_AGENT: &str = concat!("Shaddowref/", env!("CARGO_PKG_VERSION"));

/// GET `url` and return the body. Non-2xx statuses and bodies over `max_bytes` are errors.
pub fn download(url: &str, timeout: Duration, max_bytes: u64) -> anyhow::Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(true)
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut response = agent.get(url).call()?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(max_bytes)
        .read_to_vec()?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Serve exactly one HTTP response on localhost. Returns the URL and a receiver
    /// for the raw request head.
    fn serve_once(status: &str, body: Vec<u8>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/img.png", listener.local_addr().unwrap());
        let status = status.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            tx.send(head).unwrap();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        });
        (url, rx)
    }

    const T: Duration = Duration::from_secs(5);

    #[test]
    fn downloads_body_and_sends_user_agent() {
        let (url, req) = serve_once("200 OK", b"PNGDATA".to_vec());
        assert_eq!(download(&url, T, 1024).unwrap(), b"PNGDATA");
        let head = req.recv().unwrap().to_ascii_lowercase();
        assert!(head.contains("user-agent: shaddowref/"), "{head}");
    }

    #[test]
    fn http_error_status_is_an_error() {
        let (url, _req) = serve_once("404 Not Found", b"nope".to_vec());
        assert!(download(&url, T, 1024).is_err());
    }

    #[test]
    fn oversized_body_is_an_error() {
        let (url, _req) = serve_once("200 OK", vec![0u8; 4096]);
        assert!(download(&url, T, 1000).is_err());
    }

    #[test]
    fn unreachable_host_is_an_error() {
        // Port 1 on localhost: nothing listens there.
        assert!(download("http://127.0.0.1:1/x.png", T, 1024).is_err());
    }
}
