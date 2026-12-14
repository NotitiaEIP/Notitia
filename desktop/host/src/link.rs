// The link to a phone, on this computer's side: the one door it listens at, and the loop that carries a connection
// between a socket and the core (docs/adr/0020-lien-entre-appareils.md, rules 25, 35 and 36). The core says every
// byte; this only moves them.
//
// With link/network.rs, the one place of the app that opens a socket (clippy.toml): to the user's own devices, on the
// local network, while one is linked or a QR is shown, and every byte past the handshake is sealed by the core
// (product rule 1).
#![allow(clippy::disallowed_types, reason = "the link to the user's own devices, ADR 0020")]

mod network;

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notitia::{BROKEN, Connection, Session, Turn};

pub use self::network::{Announcement, Network, SystemNetwork};
use crate::desktop::{Emit, Refusal};
use crate::durable;

// As long as the QR it answers lives in the core (core/src/opening.rs): past it, a phone that connects is refused at
// the first bytes anyway.
const INVITED: Duration = Duration::from_secs(5 * 60);
// With nothing to read and nothing more to send, the other side is gone (rule 35).
const QUIET: Duration = Duration::from_secs(30);
// How often the door, or a connection waiting to read, looks whether it should stop or take a phone: a closing app
// waits for them no longer than this. Not every system wakes a read blocked on another thread when its socket is shut.
const LOOK: Duration = Duration::from_millis(100);
// How often the route is looked at while the door is wanted: the door follows a Wi-Fi changed within this.
const MOVED: Duration = Duration::from_secs(2);
// A stranger on the network who connects and says nothing holds a place for 30 seconds: the phone of the user still
// finds one.
const MOST_LIVE: usize = 4;
// Taken at one look at most: a flood of connections does not keep the door from looking whether it should close.
const MOST_ACCEPTED: usize = 16;
// One read: the largest frame of the core and its length (rule 26).
const READ_BYTES: usize = 65_537;

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// What the app wants of the door: open while a device is linked or a QR lives (rule 36). Made before the session, which
// tells its first `devices` while it opens, and fed by the events of the core and by the QR.
#[derive(Default)]
pub(crate) struct Linking {
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

#[derive(Default)]
struct Wanted {
    linked: bool,
    invited_until: Option<Instant>,
}

impl Linking {
    // Whether any device is linked, from each `devices` of the core: at launch, at each change, and after each
    // synchronisation, on whatever thread tells it, a connection's included. It never waits.
    pub(crate) fn devices(&self, any: bool) {
        let mut wanted = held(&self.wanted);
        if wanted.linked != any {
            wanted.linked = any;
            self.changed.notify_all();
        }
    }

    fn invite(&self, until: Option<Instant>) {
        held(&self.wanted).invited_until = until;
        self.changed.notify_all();
    }

    fn wants(&self) -> bool {
        held(&self.wanted).door()
    }

    // Until the door is wanted, or the app closes: no wake-up of the machine for a door nobody needs.
    fn sleep(&self, closing: &AtomicBool) {
        let mut wanted = held(&self.wanted);
        while !closing.load(Ordering::SeqCst) && !wanted.door() {
            wanted = self.changed.wait(wanted).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    // LOOK at most, less when something changes.
    fn nap(&self) {
        let wanted = held(&self.wanted);
        let _ = self.changed.wait_timeout(wanted, LOOK);
    }

    // Under the lock the keeper checks the closing under, so that it cannot miss it between its check and its wait.
    fn wake(&self) {
        let _wanted = held(&self.wanted);
        self.changed.notify_all();
    }
}

impl Wanted {
    fn door(&self) -> bool {
        self.linked || self.invited_until.is_some_and(|until| Instant::now() < until)
    }
}

// Where this computer listens: one address, that of its default route, and the same port from one launch to the next.
// Dropped, its announcement goes first, then its socket.
struct Door {
    announcement: Option<Box<dyn Announcement>>,
    listener: TcpListener,
    address: SocketAddr,
}

struct Shared {
    // Set once, when the app closes: nothing new is accepted, and every socket is shut.
    closing: AtomicBool,
    // A copy of each live socket, to shut it when the app closes.
    live: Mutex<Vec<(u64, TcpStream)>>,
    next: Mutex<u64>,
    // Every thread of the link, joined when the app closes.
    threads: Mutex<Vec<JoinHandle<()>>>,
    // Opened by the keeper or a QR, closed by the keeper alone. Never held while `wanted` is taken but to look at it.
    door: Mutex<Option<Door>>,
    linking: Arc<Linking>,
    network: Arc<dyn Network>,
    // The port of the last door: the address a phone keeps stays good from one launch to the next.
    port_file: PathBuf,
}

impl Shared {
    // Err when the system gives no thread, rather than a panic: the keeper must outlive a refusal.
    fn spawn(self: &Arc<Self>, work: impl FnOnce() + Send + 'static) -> Result<(), Refusal> {
        let handle = thread::Builder::new().spawn(work).map_err(|_| Refusal::Failed)?;
        let mut threads = held(&self.threads);
        threads.retain(|thread| !thread.is_finished());
        threads.push(handle);
        Ok(())
    }

    fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    // The door on `ip`, opened unless it is there already, and announced unless it is already. `Offline` when no
    // socket can listen there.
    fn open_on(&self, ip: IpAddr) -> Result<SocketAddr, Refusal> {
        let mut withdrawn = None;
        let opened = {
            let mut door = held(&self.door);
            match door.as_mut() {
                Some(open) if open.address.ip() == ip => {
                    if open.announcement.is_none() {
                        open.announcement = self.network.announce(ip, open.address.port());
                    }
                    Ok(open.address)
                }
                _ => {
                    // The port is let go of before it is taken again, on the new address; the old announcement after
                    // the lock, for it takes a moment to go.
                    withdrawn = door.take().and_then(|old| old.announcement);
                    self.bind(ip).map(|opened| door.insert(opened).address)
                }
            }
        };
        drop(withdrawn);
        opened
    }

    fn bind(&self, ip: IpAddr) -> Result<Door, Refusal> {
        let kept = kept_port(&self.port_file);
        let listener = match kept.and_then(|port| TcpListener::bind(SocketAddr::new(ip, port)).ok()) {
            Some(listener) => listener,
            None => TcpListener::bind(SocketAddr::new(ip, 0)).map_err(|_| Refusal::Offline)?,
        };
        listener.set_nonblocking(true).map_err(|_| Refusal::Failed)?;
        let address = listener.local_addr().map_err(|_| Refusal::Failed)?;
        if kept != Some(address.port()) {
            // Lost, it costs a phone one look through DNS-SD at the next launch.
            let _ = durable::write(&self.port_file, address.port().to_string().as_bytes());
        }
        Ok(Door { announcement: self.network.announce(ip, address.port()), listener, address })
    }

    // Unless a QR or a device wants it meanwhile: looked at under the lock of the door, which a QR opens it under.
    // Dropped outside the lock, for its announcement takes a moment to go.
    fn close_unwanted(&self) {
        let closed = {
            let mut door = held(&self.door);
            if self.linking.wants() && !self.closing() { None } else { door.take() }
        };
        drop(closed);
    }

    fn close(&self) {
        let closed = held(&self.door).take();
        drop(closed);
    }

    // The door where the route is now. With no network, nothing to listen on until one comes.
    fn follow(&self) {
        match self.network.address() {
            Some(ip) => {
                let _ = self.open_on(ip);
            }
            None => self.close(),
        }
    }

    // The phones that wait at the door.
    fn accept(self: &Arc<Self>, session: &Arc<Session>, emit: &Emit) {
        let door = held(&self.door);
        let Some(door) = door.as_ref() else { return };
        for _ in 0..MOST_ACCEPTED {
            match door.listener.accept() {
                Ok((socket, _)) => self.admit(socket, session, emit),
                // Nothing more waits, or the system refuses for now: the next look tries again.
                Err(_) => return,
            }
        }
    }

    fn admit(self: &Arc<Self>, socket: TcpStream, session: &Arc<Session>, emit: &Emit) {
        // Taken under the lock of the live sockets, which the closing app shuts under the same lock: a socket accepted
        // at that instant is either shut by it or never served.
        let mut live = held(&self.live);
        if self.closing() || live.len() >= MOST_LIVE {
            return;
        }
        let Ok(copy) = socket.try_clone() else { return };
        let id = {
            let mut next = held(&self.next);
            *next += 1;
            *next
        };
        live.push((id, copy));
        drop(live);
        let (session, emit, shared) = (session.clone(), emit.clone(), self.clone());
        if self.spawn(move || serve(socket, id, &session, &emit, &shared)).is_err() {
            // Never served: its place is given back, and the socket, dropped with the work, closes.
            held(&self.live).retain(|(live, _)| *live != id);
        }
    }
}

// The port the last door had, if the file says one.
fn kept_port(file: &Path) -> Option<u16> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok().filter(|port| *port != 0)
}

pub(crate) struct Link {
    session: Arc<Session>,
    shared: Arc<Shared>,
}

impl Link {
    // The door opens and closes by itself, as `linking` wants it. `port_file` keeps its port. `Failed` when the system
    // gives no thread for its keeper.
    pub(crate) fn new(
        session: Arc<Session>,
        emit: Emit,
        linking: Arc<Linking>,
        network: Arc<dyn Network>,
        port_file: PathBuf,
    ) -> Result<Self, Refusal> {
        let shared = Arc::new(Shared {
            closing: AtomicBool::new(false),
            live: Mutex::default(),
            next: Mutex::default(),
            threads: Mutex::default(),
            door: Mutex::default(),
            linking,
            network,
            port_file,
        });
        let (keeper, held_session) = (shared.clone(), session.clone());
        shared.spawn(move || keep(&keeper, &held_session, &emit))?;
        Ok(Self { session, shared })
    }

    // The QR for a phone to link to this computer, which gives the address of its door, open while the QR lives.
    // `Offline` with no network to be reached on, `Locked` when the core cannot link now (no key, a file of a newer app).
    pub(crate) fn invite(&self, name: &str) -> Result<String, Refusal> {
        if self.shared.closing() {
            return Err(Refusal::Failed);
        }
        let ip = self.shared.network.address().ok_or(Refusal::Offline)?;
        // Wanted before it is opened: the keeper, which closes what nobody wants, leaves it be.
        self.shared.linking.invite(Some(Instant::now() + INVITED));
        let address = self.shared.open_on(ip);
        let qr = address.and_then(|address| self.session.invite(name, &address.to_string()).ok_or(Refusal::Locked));
        if qr.is_err() {
            self.shared.linking.invite(None);
        }
        qr
    }

    // The panel of the QR closed: the door stays only for the devices linked. A connection under way goes on, for a
    // phone just linked is still receiving its first synchronisation.
    pub(crate) fn stop(&self) {
        self.shared.linking.invite(None);
    }

    #[cfg(test)]
    pub(crate) fn live(&self) -> bool {
        !held(&self.shared.live).is_empty()
    }

    #[cfg(test)]
    pub(crate) fn door(&self) -> Option<SocketAddr> {
        held(&self.shared.door).as_ref().map(|door| door.address)
    }
}

// A live connection holds the session, and so the folder: the app that closes cuts every socket, so that each loop
// reaches `closed()` at once, and waits for them and the door to let go before the next app opens (rule 35).
impl Drop for Link {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        self.shared.linking.wake();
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

// The keeper of the door, from the link's start to its end: it opens the door when a device or a QR wants it, follows
// the route, takes each phone that comes, and closes it when nobody wants it any more.
fn keep(shared: &Arc<Shared>, session: &Arc<Session>, emit: &Emit) {
    let mut looked: Option<Instant> = None;
    while !shared.closing() {
        if !shared.linking.wants() {
            shared.close_unwanted();
            looked = None;
            shared.linking.sleep(&shared.closing);
            continue;
        }
        if looked.is_none_or(|at| at.elapsed() >= MOVED) {
            looked = Some(Instant::now());
            shared.follow();
        }
        shared.accept(session, emit);
        shared.linking.nap();
    }
    shared.close();
}

// One connection, on its own thread, from the first bytes of the phone to its end, told to the window.
fn serve(mut socket: TcpStream, id: u64, session: &Arc<Session>, emit: &Emit, shared: &Shared) {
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
            return ended(connection.closed());
        }
        if let Some(end) = turn.end {
            return end.json();
        }
        turn = if turn.more {
            connection.receive(&[])
        } else {
            match socket.read(&mut buffer) {
                Ok(0) => return ended(connection.closed()),
                Ok(read) => connection.receive(&buffer[..read]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                // The 30 seconds of quiet, a socket reset, or the app that closes.
                Err(_) => return ended(connection.closed()),
            }
        };
    }
}

// The core ends every connection whose socket ended. One that had ended already says nothing more: its last bytes did
// not leave, a disk full under the last piece of a file say, which is broken, and never a loop.
fn ended(turn: Turn) -> String {
    turn.end.map_or_else(|| BROKEN.to_owned(), |end| end.json())
}

// The name the phone shows for this computer: the one its system gives it, or `fallback`.
pub(crate) fn computer_name(fallback: &str) -> String {
    let named =
        std::env::var("COMPUTERNAME").ok().or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok());
    let name = named.as_deref().map(str::trim).filter(|name| !name.is_empty());
    name.unwrap_or(fallback).chars().take(64).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    // The keeper asleep in `sleep`, on a thread of its own, as in the app.
    fn asleep(linking: &Arc<Linking>, closing: &Arc<AtomicBool>) -> JoinHandle<()> {
        let (linking, closing) = (linking.clone(), closing.clone());
        let keeper = thread::spawn(move || linking.sleep(&closing));
        thread::sleep(Duration::from_millis(100));
        keeper
    }

    fn woken(keeper: &JoinHandle<()>) -> bool {
        let until = Instant::now() + Duration::from_secs(2);
        while !keeper.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        keeper.is_finished()
    }

    #[test]
    fn the_keeper_sleeps_through_the_same_news_and_wakes_for_a_device() {
        let (linking, closing) = (Arc::new(Linking::default()), Arc::new(AtomicBool::new(false)));
        let keeper = asleep(&linking, &closing);
        for _ in 0..1_000 {
            linking.devices(false);
        }
        thread::sleep(Duration::from_millis(100));
        assert!(!keeper.is_finished(), "no device, no QR: the door is not wanted");
        linking.devices(true);
        assert!(woken(&keeper));
        assert!(linking.wants());
        linking.devices(false);
        assert!(!linking.wants());
    }

    #[test]
    fn the_keeper_wakes_for_a_qr_and_sleeps_again_once_it_is_over() {
        let (linking, closing) = (Arc::new(Linking::default()), Arc::new(AtomicBool::new(false)));
        let keeper = asleep(&linking, &closing);
        linking.invite(Some(Instant::now() + INVITED));
        assert!(woken(&keeper));
        linking.invite(Some(Instant::now()));
        assert!(!linking.wants(), "a QR past its time wants nothing");
        linking.invite(None);
        let again = asleep(&linking, &closing);
        thread::sleep(Duration::from_millis(100));
        assert!(!again.is_finished());
        closing.store(true, Ordering::SeqCst);
        linking.wake();
        assert!(woken(&again));
    }

    #[test]
    fn the_keeper_wakes_when_the_app_closes() {
        let (linking, closing) = (Arc::new(Linking::default()), Arc::new(AtomicBool::new(false)));
        let keeper = asleep(&linking, &closing);
        closing.store(true, Ordering::SeqCst);
        linking.wake();
        assert!(woken(&keeper));
    }

    #[test]
    fn a_port_is_read_back_only_when_the_file_says_one() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("link-port");
        assert_eq!(kept_port(&file), None);
        for (written, read) in
            [("47231", Some(47_231)), ("47231\n", Some(47_231)), ("0", None), ("70000", None), ("x", None)]
        {
            std::fs::write(&file, written).unwrap();
            assert_eq!(kept_port(&file), read, "{written:?}");
        }
    }
}
