//! `beize-app-names` – whom apps ask for names (ADR 0039 §3). A name on the
//! internet it passes on to systemd-resolved, as it came, and the answer
//! back; whatever else is asked is nowhere (`asked`).
//!
//! It runs while an app with a network of its own does, as a user without
//! rights.

use std::collections::HashMap;
use std::ffi::c_int;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use beize_apps::asked::{Asked, asked};

const HERE: (Ipv4Addr, u16) = (Ipv4Addr::new(198, 18, 0, 53), 53);
const RESOLVED: (Ipv4Addr, u16) = (Ipv4Addr::new(127, 0, 0, 53), 53);
/// Longer than resolved itself looks.
const PATIENCE: Duration = Duration::from_secs(30);
/// Questions one app may have open: a browser's page asks for dozens. Beyond
/// it is not heard, and asks again.
const AT_ONCE: usize = 128;
const LARGEST: usize = 65535;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const std::ffi::c_char) -> c_int;
}

fn main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> io::Result<()> {
    let socket = Arc::new(UdpSocket::bind(HERE)?);
    let listener = TcpListener::bind(HERE)?;
    let open = Open::default();
    // SAFETY: a string that ends in NUL.
    unsafe { sd_notify(1, c"READY=1".as_ptr()) };
    {
        let open = open.clone();
        thread::Builder::new().spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => at_once(&open, stream.peer_addr(), move || {
                        let _ = connection(stream);
                    }),
                    // Too many files at once: they end by themselves.
                    Err(_) => thread::sleep(Duration::from_millis(100)),
                }
            }
        })?;
    }
    let mut message = vec![0; LARGEST];
    loop {
        // An error is what became of an answer before; the next one counts.
        let Ok((length, from)) = socket.recv_from(&mut message) else {
            continue;
        };
        match asked(&message[..length]) {
            Some(Asked::Nowhere(answer)) => {
                let _ = socket.send_to(&answer, from);
            }
            Some(Asked::Internet) => {
                let (question, socket) = (message[..length].to_vec(), Arc::clone(&socket));
                at_once(&open, Ok(from), move || {
                    if let Ok(answer) = by_packet(&question) {
                        let _ = socket.send_to(&answer, from);
                    }
                });
            }
            None => {}
        }
    }
}

fn by_packet(question: &[u8]) -> io::Result<Vec<u8>> {
    let resolved = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    resolved.connect(RESOLVED)?;
    resolved.set_read_timeout(Some(PATIENCE))?;
    resolved.send(question)?;
    let mut answer = vec![0; LARGEST];
    let length = resolved.recv(&mut answer)?;
    answer.truncate(length);
    Ok(answer)
}

/// Questions one after the other, each with its length before it.
fn connection(mut app: TcpStream) -> io::Result<()> {
    app.set_read_timeout(Some(PATIENCE))?;
    app.set_write_timeout(Some(PATIENCE))?;
    loop {
        let question = message(&mut app)?;
        let answer = match asked(&question) {
            Some(Asked::Nowhere(answer)) => answer,
            Some(Asked::Internet) => {
                let mut resolved = TcpStream::connect(RESOLVED)?;
                resolved.set_read_timeout(Some(PATIENCE))?;
                send(&mut resolved, &question)?;
                message(&mut resolved)?
            }
            None => return Ok(()),
        };
        send(&mut app, &answer)?;
    }
}

fn message(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut length = [0; 2];
    stream.read_exact(&mut length)?;
    let mut message = vec![0; usize::from(u16::from_be_bytes(length))];
    stream.read_exact(&mut message)?;
    Ok(message)
}

fn send(stream: &mut TcpStream, message: &[u8]) -> io::Result<()> {
    let length = u16::try_from(message.len()).map_err(io::Error::other)?;
    stream.write_all(&[&length.to_be_bytes(), message].concat())
}

/// How many questions each app has open, by its address.
type Open = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// Runs `work` beside all other, unless the app has too much going.
fn at_once(open: &Open, from: io::Result<SocketAddr>, work: impl FnOnce() + Send + 'static) {
    let Ok(from) = from.map(|from| from.ip()) else {
        return;
    };
    {
        let mut open = open.lock().unwrap_or_else(PoisonError::into_inner);
        let its = open.entry(from).or_default();
        if *its >= AT_ONCE {
            return;
        }
        *its += 1;
    }
    let done = Done(Arc::clone(open), from);
    // Not started, it is dropped, and with it `done`.
    let _ = thread::Builder::new().spawn(move || {
        let _done = done;
        work();
    });
}

struct Done(Open, IpAddr);

impl Drop for Done {
    fn drop(&mut self) {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(its) = open.get_mut(&self.1) {
            *its -= 1;
            if *its == 0 {
                open.remove(&self.1);
            }
        }
    }
}
