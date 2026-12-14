//! Services on the host for the guest to reach through QEMU's user-mode
//! network (slirp), which carries the guest's 10.0.2.2 to the host's
//! 127.0.0.1. They listen on 127.0.0.1 only (never the wildcard address:
//! Windows's firewall would ask about it), on ports chosen at run time.
//!
//! * [`UdpEcho`]: sends every datagram back to where it came from.

use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

pub struct UdpEcho {
    pub port: u16,
    /// Datagrams echoed.
    pub echoed: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl UdpEcho {
    pub fn start() -> Result<UdpEcho, String> {
        let sock = UdpSocket::bind("127.0.0.1:0").map_err(|e| format!("UDP echo service: {e}"))?;
        let port = sock.local_addr().map_err(|e| e.to_string())?.port();
        sock.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let echoed = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, halt) = (echoed.clone(), stop.clone());
        thread::spawn(move || {
            let mut buf = vec![0u8; 65_536];
            while !halt.load(Ordering::Relaxed) {
                if let Ok((len, from)) = sock.recv_from(&mut buf) {
                    if sock.send_to(&buf[..len], from).is_ok() {
                        n.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        });
        Ok(UdpEcho { port, echoed, stop })
    }
}

impl Drop for UdpEcho {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagrams_come_back() {
        let e = UdpEcho::start().unwrap();
        let c = UdpSocket::bind("127.0.0.1:0").unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        for n in [0usize, 1, 1472, 8000] {
            let d: Vec<u8> = (0..n).map(|i| i as u8).collect();
            c.send_to(&d, ("127.0.0.1", e.port)).unwrap();
            let mut b = vec![0u8; 65_536];
            let (len, _) = c.recv_from(&mut b).unwrap();
            assert_eq!(&b[..len], &d[..]);
        }
        assert_eq!(e.echoed.load(Ordering::Relaxed), 4);
    }
}
