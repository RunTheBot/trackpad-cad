use crate::{Frame, Response};
use std::{
    io::{self, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_millis(300);
struct State {
    snapshot: Option<(Frame, Instant)>,
    reply: Option<Reply>,
    socket: Option<TcpStream>,
    stopped: bool,
}
pub struct Reply {
    pub response: Response,
    pub source: Frame,
    pub sent: Instant,
}
pub struct Bridge {
    shared: Arc<(Mutex<State>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}
impl Bridge {
    pub fn start() -> Self {
        Self::connect_to("127.0.0.1:17831".parse().unwrap())
    }
    pub fn connect_to(address: SocketAddr) -> Self {
        let shared = Arc::new((
            Mutex::new(State {
                snapshot: None,
                reply: None,
                socket: None,
                stopped: false,
            }),
            Condvar::new(),
        ));
        let worker = Arc::clone(&shared);
        let thread = thread::spawn(move || run(worker, address));
        Self {
            shared,
            thread: Some(thread),
        }
    }
    pub fn publish(&self, mut frame: Frame) {
        let (lock, cv) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((previous, _)) = &state.snapshot {
            frame.toggle |= previous.toggle;
        }
        state.snapshot = Some((frame, Instant::now()));
        cv.notify_one();
    }
    pub fn take_reply(&self) -> Option<Reply> {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reply
            .take()
    }
    pub fn stop(&mut self) {
        let (lock, cv) = &*self.shared;
        {
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.stopped = true;
            if let Some(socket) = state.socket.take() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
        cv.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop();
    }
}
fn wait(shared: &Arc<(Mutex<State>, Condvar)>, duration: Duration) -> bool {
    let (lock, cv) = &**shared;
    let state = lock.lock().unwrap_or_else(|e| e.into_inner());
    if state.stopped {
        return true;
    }
    cv.wait_timeout_while(state, duration, |s| !s.stopped)
        .unwrap_or_else(|e| e.into_inner())
        .0
        .stopped
}
fn run(shared: Arc<(Mutex<State>, Condvar)>, address: SocketAddr) {
    let mut client: Option<Client> = None;
    loop {
        let frame = {
            let (lock, cv) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            while state.snapshot.is_none() && !state.stopped {
                state = cv.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            if state.stopped {
                break;
            }
            state.snapshot.take().expect("snapshot checked")
        };
        let (frame, published) = frame;
        if client.is_none() && published.elapsed() > Duration::from_millis(250) {
            continue;
        }
        let reconnecting = client.is_none();
        let result = (|| -> io::Result<Reply> {
            if client.is_none() {
                client = Some(Client::connect(address, &shared)?);
            }
            if reconnecting && published.elapsed() > Duration::from_millis(250) {
                return Err(io::Error::other("stale snapshot"));
            }
            let client = client.as_mut().unwrap();
            let sent = Instant::now();
            let body = serde_json::to_vec(&frame).map_err(io::Error::other)?;
            let response = client.request("POST", "/api/inventor/frame", &body)?;
            Ok(Reply {
                response: serde_json::from_slice(&response).map_err(io::Error::other)?,
                source: frame,
                sent,
            })
        })();
        match result {
            Ok(reply) => {
                let elapsed = reply.sent.elapsed();
                shared.0.lock().unwrap_or_else(|e| e.into_inner()).reply = Some(reply);
                if wait(
                    &shared,
                    Duration::from_micros(16667).saturating_sub(elapsed),
                ) {
                    break;
                }
            }
            Err(_) => {
                client = None;
                {
                    let mut state = shared.0.lock().unwrap_or_else(|e| e.into_inner());
                    state.reply = None;
                    state.socket = None;
                }
                if wait(&shared, Duration::from_secs(1)) {
                    break;
                }
            }
        }
    }
}
struct Client {
    reader: BufReader<TcpStream>,
    token: String,
}
impl Client {
    fn connect(address: SocketAddr, shared: &Arc<(Mutex<State>, Condvar)>) -> io::Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(1);
        let stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        {
            let mut state = shared.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.stopped {
                return Err(io::Error::other("stopped"));
            }
            state.socket = Some(stream.try_clone()?);
        }
        let mut client = Self {
            reader: BufReader::new(stream),
            token: String::new(),
        };
        let bytes = client.request_until("GET", "/api/session", &[], deadline)?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        client.token = value
            .get("token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.contains(['\r', '\n']))
            .ok_or_else(|| io::Error::other("invalid session token"))?
            .to_owned();
        Ok(client)
    }
    fn request(&mut self, method: &str, path: &str, body: &[u8]) -> io::Result<Vec<u8>> {
        self.request_until(method, path, body, Instant::now() + Duration::from_secs(1))
    }
    fn timeout(&self, deadline: Instant) -> io::Result<()> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "request deadline"))?;
        self.reader
            .get_ref()
            .set_read_timeout(Some(remaining.min(TIMEOUT)))?;
        self.reader
            .get_ref()
            .set_write_timeout(Some(remaining.min(TIMEOUT)))
    }
    fn line(&mut self, deadline: Instant) -> io::Result<String> {
        let mut bytes = Vec::new();
        loop {
            self.timeout(deadline)?;
            let mut byte = [0];
            self.reader.read_exact(&mut byte)?;
            bytes.push(byte[0]);
            if bytes.len() > 8192 {
                return Err(io::Error::other("header line too large"));
            }
            if byte[0] == b'\n' {
                break;
            }
        }
        String::from_utf8(bytes).map_err(io::Error::other)
    }
    fn request_until(
        &mut self,
        method: &str,
        path: &str,
        body: &[u8],
        deadline: Instant,
    ) -> io::Result<Vec<u8>> {
        let headers = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:17831\r\nOrigin: http://127.0.0.1:17831\r\nx-trackpad-token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
            self.token,
            body.len()
        );
        for mut data in [headers.as_bytes(), body] {
            while !data.is_empty() {
                self.timeout(deadline)?;
                let n = self.reader.get_mut().write(data)?;
                if n == 0 {
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "request"));
                }
                data = &data[n..];
            }
        }
        let line = self.line(deadline)?;
        if line.split_whitespace().nth(1) != Some("200") {
            return Err(io::Error::other("HTTP status"));
        }
        let mut length = None;
        let mut total = line.len();
        loop {
            let line = self.line(deadline)?;
            total += line.len();
            if total > 65536 {
                return Err(io::Error::other("headers too large"));
            }
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = Some(value.trim().parse::<usize>().map_err(io::Error::other)?);
                }
            }
        }
        let length = length
            .filter(|n| *n <= 1_048_576)
            .ok_or_else(|| io::Error::other("invalid content length"))?;
        let mut body = vec![0; length];
        let mut offset = 0;
        while offset < length {
            self.timeout(deadline)?;
            let n = self.reader.read(&mut body[offset..])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "response body",
                ));
            }
            offset += n;
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::BufRead, net::TcpListener};
    fn frame() -> Frame {
        Frame {
            session: "a".repeat(32),
            context: "doc".into(),
            active: false,
            shift: false,
            toggle: false,
            resume_auto: false,
            camera: None,
            pick: None,
        }
    }
    #[test]
    fn exchange_and_stop() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            for i in 0..2 {
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                assert!(first.starts_with(if i == 0 {
                    "GET /api/session "
                } else {
                    "POST /api/inventor/frame "
                }));
                let mut length = 0;
                let mut headers = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with("content-length:") {
                        length = line.split_once(':').unwrap().1.trim().parse().unwrap();
                    }
                    headers.push_str(&line);
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                if i == 1 {
                    assert!(headers.contains("x-trackpad-token: secret"));
                    assert_eq!(
                        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["context"],
                        "doc"
                    );
                }
                let response = if i == 0 {
                    r#"{"token":"secret"}"#
                } else {
                    r#"{"camera":null,"contactsDown":false,"toggleKey":"F8","enabled":true}"#
                };
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
        });
        let mut bridge = Bridge::connect_to(addr);
        bridge.publish(frame());
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(reply) = bridge.take_reply() {
                assert!(reply.response.enabled);
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        let start = Instant::now();
        bridge.stop();
        assert!(start.elapsed() < Duration::from_millis(1500));
        server.join().unwrap();
    }
    #[test]
    fn preserves_toggle_and_recovers_poisoned_mutex() {
        let shared = Arc::new((
            Mutex::new(State {
                snapshot: None,
                reply: None,
                socket: None,
                stopped: false,
            }),
            Condvar::new(),
        ));
        let poison = Arc::clone(&shared);
        let _ = thread::spawn(move || {
            let _guard = poison.0.lock().unwrap();
            panic!("poison");
        })
        .join();
        let bridge = Bridge {
            shared: Arc::clone(&shared),
            thread: None,
        };
        let mut first = frame();
        first.toggle = true;
        bridge.publish(first);
        bridge.publish(frame());
        let mut state = shared.0.lock().unwrap_or_else(|e| e.into_inner());
        assert!(state.snapshot.take().unwrap().0.toggle);
        drop(state);
        bridge.publish(frame());
        assert!(
            !shared
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .snapshot
                .as_ref()
                .unwrap()
                .0
                .toggle
        );
    }
    #[test]
    fn rejects_long_header_line() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "x".repeat(8192));
        });
        let stream = TcpStream::connect(address).unwrap();
        let mut client = Client {
            reader: BufReader::new(stream),
            token: String::new(),
        };
        assert!(client.request("GET", "/", &[]).is_err());
        server.join().unwrap();
    }
    #[test]
    fn request_has_overall_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for byte in b"HTTP/1.1 200 OK\r\n" {
                if stream.write_all(&[*byte]).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        });
        let stream = TcpStream::connect(address).unwrap();
        let mut client = Client {
            reader: BufReader::new(stream),
            token: String::new(),
        };
        let start = Instant::now();
        assert!(client.request("GET", "/", &[]).is_err());
        assert!(start.elapsed() < Duration::from_millis(1400));
        drop(client);
        server.join().unwrap();
    }
    #[test]
    fn stale_pending_frame_is_discarded_after_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
        });
        let mut bridge = Bridge::connect_to(address);
        bridge.publish(frame());
        server.join().unwrap();
        thread::sleep(Duration::from_millis(100));
        let mut stale = frame();
        stale.toggle = true;
        bridge.publish(stale);
        thread::sleep(Duration::from_millis(1200));
        assert!(
            bridge
                .shared
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .snapshot
                .is_none()
        );
        bridge.stop();
    }
}
