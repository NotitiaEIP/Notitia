// The local network as the link sees it: the address this computer is reached at, and the announcement by which a
// phone finds it there (docs/adr/0020-lien-entre-appareils.md, rule 36). With link.rs, the one place of the app that
// opens a socket (clippy.toml).
#![allow(clippy::disallowed_types, reason = "the link to the user's own devices, ADR 0020")]

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::time::Duration;

use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};

// What every Notitia announces and looks for (ADR 0020, decision 7).
const SERVICE: &str = "_notitia._tcp.local.";
// How long an announcement that goes waits for its goodbye to leave, then for its thread to stop: a closing app waits
// no longer.
const GOODBYE: Duration = Duration::from_millis(500);

// Where the link listens and how it is found: the system's, or a stand-in in the tests.
pub trait Network: Send + Sync {
    // The address this computer is reached at on the local network. None with no network.
    fn address(&self) -> Option<IpAddr>;
    // The door on `ip:port`, announced until what is returned is dropped. None when it cannot be announced: a phone
    // still reaches the computer at the address it kept.
    fn announce(&self, ip: IpAddr, port: u16) -> Option<Box<dyn Announcement>>;
}

// Holds an announcement while it is heard. Dropping it withdraws it.
pub trait Announcement: Send {}

pub struct SystemNetwork;

impl Network for SystemNetwork {
    fn address(&self) -> Option<IpAddr> {
        local_address()
    }

    fn announce(&self, ip: IpAddr, port: u16) -> Option<Box<dyn Announcement>> {
        Some(Box::new(Announced::start(ip, port)?))
    }
}

// The address the default route leaves by, not that of a container or a virtual machine. A UDP socket that connects
// sends nothing: the system only chooses the route.
fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

// A DNS-SD responder of its own, on its own thread, for as long as the door it announces.
struct Announced {
    daemon: ServiceDaemon,
    name: String,
}

impl Announcement for Announced {}

impl Announced {
    fn start(ip: IpAddr, port: u16) -> Option<Self> {
        let service = service(&drawn()?, ip, port)?;
        let announced = Self { daemon: ServiceDaemon::new().ok()?, name: service.get_fullname().to_owned() };
        // Heard on the one interface of the address: never on a container's, a virtual machine's or the loopback.
        let daemon = &announced.daemon;
        daemon.disable_interface(IfKind::All).ok()?;
        daemon.enable_interface(IfKind::Addr(ip)).ok()?;
        daemon.register(service).ok()?;
        Some(announced)
    }
}

impl Drop for Announced {
    fn drop(&mut self) {
        if let Ok(withdrawn) = self.daemon.unregister(&self.name) {
            let _ = withdrawn.recv_timeout(GOODBYE);
        }
        if let Ok(stopped) = self.daemon.shutdown() {
            let _ = stopped.recv_timeout(GOODBYE);
        }
    }
}

// A name drawn at each opening, so that nothing heard on one network follows the computer to another.
fn drawn() -> Option<String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

// What the network hears of this computer: the drawn name, for the instance and the host alike, its one address and
// its port. No TXT, never the name of the user nor of the computer (product rule 1). A phone tries its known keys on
// whatever it finds (ADR 0020, rule 17): the name tells it nothing, and needs not.
fn service(name: &str, ip: IpAddr, port: u16) -> Option<ServiceInfo> {
    ServiceInfo::new(SERVICE, name, &format!("{name}.local."), ip, port, None).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_service_says_nothing_of_the_user() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
        let service = service("0123456789abcdef", ip, 47_231).unwrap();
        assert_eq!(service.get_type(), SERVICE);
        assert_eq!(service.get_fullname(), "0123456789abcdef._notitia._tcp.local.");
        assert_eq!(service.get_hostname(), "0123456789abcdef.local.");
        assert_eq!(service.get_port(), 47_231);
        assert_eq!(*service.get_addresses(), HashSet::from([ip]));
        assert!(service.get_properties().is_empty(), "a TXT record says what is in the clear");
    }

    #[test]
    fn a_name_is_drawn_anew_at_each_opening() {
        let (one, two) = (drawn().unwrap(), drawn().unwrap());
        assert_ne!(one, two);
        for name in [one, two] {
            assert_eq!(name.len(), 16);
            assert!(name.chars().all(|char| char.is_ascii_hexdigit() && !char.is_ascii_uppercase()), "{name}");
        }
    }

    // cargo test -p notitia-desktop-host -- --ignored, on a machine whose network carries multicast: the announcement
    // is heard by a second responder, as a phone would hear it, then its goodbye.
    #[test]
    #[ignore = "needs a local network that carries multicast"]
    fn the_announcement_is_heard_on_the_network_then_withdrawn() {
        use mdns_sd::ServiceEvent;
        let ip = local_address().expect("a local network");
        let announced = SystemNetwork.announce(ip, 47_231).expect("announced");
        let browser = ServiceDaemon::new().unwrap();
        let heard = browser.browse(SERVICE).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let resolved = loop {
            match heard.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                Ok(ServiceEvent::ServiceResolved(resolved)) if resolved.get_port() == 47_231 => break resolved,
                Ok(_) => {}
                Err(_) => panic!("never heard"),
            }
        };
        let IpAddr::V4(v4) = ip else { panic!("the default route is IPv4") };
        assert_eq!(resolved.get_addresses_v4(), HashSet::from([v4]));
        assert!(resolved.get_properties().is_empty());
        drop(announced);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match heard.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                Ok(ServiceEvent::ServiceRemoved(_, name)) if name == resolved.get_fullname() => break,
                Ok(_) => {}
                Err(_) => panic!("never withdrawn"),
            }
        }
        let _ = browser.shutdown();
    }
}
