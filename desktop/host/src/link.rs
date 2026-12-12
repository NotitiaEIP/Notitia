// The link to a phone, on this computer's side: where it listens, and the loop that carries a connection between a
// socket and the core (docs/adr/0020-lien-entre-appareils.md, rules 25 and 35). The core says every byte; this only
// moves them.
//
// The one place of the app that opens a socket (clippy.toml): to the user's own devices, on the local network, for the
// time of a QR or of a connection, and every byte past the handshake is sealed by the core (product rule 1).
#![allow(clippy::disallowed_types, reason = "the link to the user's own devices, ADR 0020")]

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notitia::{BROKEN, Connection, Session};

use crate::desktop::{Emit, Refusal};

// As long as the QR it answers lives in the core (core/src/opening.rs): past it, a phone that connects is refused at
// the first bytes anyway.
const INVITED: Duration = Duration::from_secs(5 * 60);
// With nothing to read and nothing more to send, the other side is gone (rule 35).
const QUIET: Duration = Duration::from_secs(30);
// How often a listener, or a connection waiting to read, looks whether it should stop: a closing app waits for them no
// longer than this. Not every system wakes a read blocked on another thread when its socket is shut.
const LOOK: Duration = Duration::from_millis(100);
// A stranger on the network who connects and says nothing holds a place for 30 seconds: the phone of the user still
// finds one.
const MOST_LIVE: usize = 4;
// One read: the largest frame of the core and its length (rule 26).
const READ_BYTES: usize = 65_537;

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Default)]
struct Shared {
    // Set once, when the app closes: nothing new is accepted, and every socket is shut.
    closing: AtomicBool,
    // A copy of each live socket, to shut it when the app closes.
    live: Mutex<Vec<(u64, TcpStream)>>,
    next: Mutex<u64>,
    // Every thread of the link, joined when the app closes.
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Shared {
    fn spawn(self: &Arc<Self>, work: impl FnOnce() + Send + 'static) {
        let handle = thread::spawn(work);
        let mut threads = held(&self.threads);
        threads.retain(|thread| !thread.is_finished());
        threads.push(handle);
    }

    fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }
}

pub(crate) struct Link {
    session: Arc<Session>,
    emit: Emit,
    shared: Arc<Shared>,
    // The listener of the QR shown now: a new QR, the panel closed or a phone linked stops it.
    listening: Mutex<Option<Arc<AtomicBool>>>,
}

impl Link {
    pub(crate) fn new(session: Arc<Session>, emit: Emit) -> Self {
        Self { session, emit, shared: Arc::default(), listening: Mutex::new(None) }
    }

    // The QR for a phone to link to this computer, which listens on the local network while it lives. `Offline` with no
    // network to be reached on, `Locked` when the core cannot link now (no key, a file of a newer app).
    pub(crate) fn invite(&self, name: &str) -> Result<String, Refusal> {
        self.invite_on(local_address().ok_or(Refusal::Offline)?, name)
    }

    pub(crate) fn invite_on(&self, ip: IpAddr, name: &str) -> Result<String, Refusal> {
        if self.shared.closing() {
            return Err(Refusal::Failed);
        }
        // On the one address the QR gives, not on every network this computer is on.
        let listener = TcpListener::bind(SocketAddr::new(ip, 0)).map_err(|_| Refusal::Offline)?;
        listener.set_nonblocking(true).map_err(|_| Refusal::Failed)?;
        let address = listener.local_addr().map_err(|_| Refusal::Failed)?;
        let qr = self.session.invite(name, &address.to_string()).ok_or(Refusal::Locked)?;
        let stop = Arc::new(AtomicBool::new(false));
        self.replace_listening(Some(stop.clone()));
        let (session, emit, shared) = (self.session.clone(), self.emit.clone(), self.shared.clone());
        self.shared.spawn(move || listen(&listener, &stop, &session, &emit, &shared));
        Ok(qr)
    }

    // The panel of the QR closed: nothing more is accepted. A connection under way goes on, for a phone just linked
    // is still receiving its first synchronisation.
    pub(crate) fn stop(&self) {
        self.replace_listening(None);
    }

    #[cfg(test)]
    pub(crate) fn live(&self) -> bool {
        !held(&self.shared.live).is_empty()
    }

    fn replace_listening(&self, next: Option<Arc<AtomicBool>>) {
        let before = std::mem::replace(&mut *held(&self.listening), next);
        if let Some(before) = before {
            before.store(true, Ordering::SeqCst);
        }
    }
}

// A live connection holds the session, and so the folder: the app that closes cuts every socket, so that each loop
// reaches `closed()` at once, and waits for them to let go before the next app opens (rule 35).
impl Drop for Link {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        self.stop();
        for (_, socket) in held(&self.shared.live).iter() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        loop {
            let threads: Vec<JoinHandle<()>> = held(&self.shared.threads).drain(..).collect();
            if threads.is_empty() {
                return;
            }
            for thread in threads {
                let _ = thread.join();
            }
        }
    }
}

fn listen(listener: &TcpListener, stop: &Arc<AtomicBool>, session: &Arc<Session>, emit: &Emit, shared: &Arc<Shared>) {
    let until = Instant::now() + INVITED;
    while !stop.load(Ordering::SeqCst) && !shared.closing() && Instant::now() < until {
        match listener.accept() {
            Ok((socket, _)) => {
                // Taken under the lock of the live sockets, which the closing app shuts under the same lock: a socket
                // accepted at that instant is either shut by it or never served.
                let mut live = held(&shared.live);
                if shared.closing() || live.len() >= MOST_LIVE {
                    continue;
                }
                let Ok(copy) = socket.try_clone() else { continue };
                let id = {
                    let mut next = held(&shared.next);
                    *next += 1;
                    *next
                };
                live.push((id, copy));
                drop(live);
                let (session, emit, shared_too, stop) = (session.clone(), emit.clone(), shared.clone(), stop.clone());
                shared.spawn(move || serve(socket, id, &session, &emit, &shared_too, &stop));
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => thread::sleep(LOOK),
            Err(_) => thread::sleep(LOOK),
        }
    }
}

// One connection, on its own thread, from the first bytes of the phone to its end, told to the window. A phone linked
// and synchronised has used the QR: its listener stops.
fn serve(mut socket: TcpStream, id: u64, session: &Arc<Session>, emit: &Emit, shared: &Shared, listening: &AtomicBool) {
    // A phone that stops reading fills the buffers of TCP: a write waits as long as the quiet, then the connection is cut.
    let timed = socket.set_read_timeout(Some(LOOK)).is_ok() && socket.set_write_timeout(Some(QUIET)).is_ok();
    let end = if socket.set_nonblocking(false).is_ok() && timed {
        let _ = socket.set_nodelay(true);
        carry(session.answer(), &mut Watched { socket: &mut socket, closing: &shared.closing })
    } else {
        BROKEN.to_owned()
    };
    let _ = socket.shutdown(Shutdown::Write);
    held(&shared.live).retain(|(live, _)| *live != id);
    if end.starts_with(r#"{"type":"synced""#) {
        listening.store(true, Ordering::SeqCst);
    }
    emit(connection_event(&end));
}

// A socket read a little at a time: the read ends after QUIET with nothing, or as soon as the app closes.
struct Watched<'a> {
    socket: &'a mut TcpStream,
    closing: &'a AtomicBool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let since = Instant::now();
        loop {
            match self.socket.read(buffer) {
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if self.closing.load(Ordering::SeqCst) {
                        return Err(ErrorKind::ConnectionAborted.into());
                    }
                    if since.elapsed() >= QUIET {
                        return Err(error);
                    }
                }
                read => return read,
            }
        }
    }
}

impl Write for Watched<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.socket.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.socket.flush()
    }
}

// The end of a connection, as the window reads it: {"type":"connection","end":<core/tests/fixtures/bridge/connection.json>}.
pub(crate) fn connection_event(end: &str) -> String {
    format!(r#"{{"type":"connection","end":{end}}}"#)
}

// The loop of an app, written once (rule 35), on any socket: what the core gives is written, what the socket gives is
// handed to the core, until the core says the end. A fault of the core ends the connection as broken, ours and never
// the user's: the connection, dropped on the way, lets go of the session.
pub(crate) fn carry(mut connection: Connection, socket: &mut (impl Read + Write)) -> String {
    panic::catch_unwind(AssertUnwindSafe(|| pump(&mut connection, socket))).unwrap_or_else(|_| BROKEN.to_owned())
}

fn pump(connection: &mut Connection, socket: &mut (impl Read + Write)) -> String {
    let mut buffer = vec![0; READ_BYTES];
    let mut turn = connection.receive(&[]);
    loop {
        if socket.write_all(&turn.send).and_then(|()| socket.flush()).is_err() {
            turn = connection.closed();
        }
        if let Some(end) = turn.end {
            return end.json();
        }
        turn = if turn.more {
            connection.receive(&[])
        } else {
            match socket.read(&mut buffer) {
                Ok(0) => connection.closed(),
                Ok(read) => connection.receive(&buffer[..read]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                // The 30 seconds of quiet, a socket reset, or the app that closes.
                Err(_) => connection.closed(),
            }
        };
    }
}

// The address this computer is reached at on the local network: the one its default route leaves by, not that of a
// container or a virtual machine. A UDP socket that connects sends nothing: the system only chooses the route.
fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

// The name the phone shows for this computer: the one its system gives it, or `fallback`.
pub(crate) fn computer_name(fallback: &str) -> String {
    let named =
        std::env::var("COMPUTERNAME").ok().or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok());
    let name = named.as_deref().map(str::trim).filter(|name| !name.is_empty());
    name.unwrap_or(fallback).chars().take(64).collect()
}
