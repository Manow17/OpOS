//! A VNC client that asks QEMU for another size of the screen (`Machine`'s
//! `vnc_port`), for [`super::modes`]. Piece 23's.
//!
//! As much of RFB 3.8 (RFC 6143) as that takes: the handshake without a
//! password, and the community's extension "ExtendedDesktopSize", with
//! which a client may ask for a size. What the server sends is read and
//! thrown away: the pictures are taken over QMP.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, Instant};

const VERSION: &[u8; 12] = b"RFB 003.008\n";
const NO_PASSWORD: u8 = 1;
const SET_ENCODINGS: u8 = 2;
const UPDATE_REQUEST: u8 = 3;
const SET_DESKTOP_SIZE: u8 = 251;
const RAW: i32 = 0;
const DESKTOP_SIZE: i32 = -223;
const EXTENDED_DESKTOP_SIZE: i32 = -308;

/// A connection to QEMU's VNC server.
pub struct Client {
    stream: TcpStream,
}

impl Client {
    pub fn connect(port: u16) -> Result<Client, String> {
        let end = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => break s,
                Err(e) if Instant::now() > end => return Err(format!("connecting to VNC: {e}")),
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        };
        let mut c = Client { stream };
        c.shake_hands().map_err(|e| format!("VNC's handshake: {e}"))?;
        Ok(c)
    }

    fn shake_hands(&mut self) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        self.stream.set_read_timeout(Some(Duration::from_secs(20))).map_err(io)?;
        let theirs: [u8; 12] = self.read()?;
        if !theirs.starts_with(b"RFB 003.") {
            return Err(format!("not a VNC server: {theirs:?}"));
        }
        self.send(VERSION)?;
        let [count] = self.read()?;
        if !self.read_bytes(count.into())?.contains(&NO_PASSWORD) {
            return Err("the server wants a password".into());
        }
        self.send(&[NO_PASSWORD])?;
        if self.read::<4>()? != [0; 4] {
            return Err("the server refused".into());
        }
        // The screen may be shared; the server tells its size and name.
        self.send(&[1])?;
        let [w0, w1, h0, h1]: [u8; 4] = self.read()?;
        self.read::<16>()?;
        let name = u32::from_be_bytes(self.read()?);
        self.read_bytes(name as usize)?;

        self.send(&encodings(&[RAW, DESKTOP_SIZE, EXTENDED_DESKTOP_SIZE]))?;
        // The answer to a first request says that the size may be set.
        self.send(&[UPDATE_REQUEST, 0, 0, 0, 0, 0, w0, w1, h0, h1])?;
        // Whatever comes now is of no interest, but must not pile up.
        self.stream.set_read_timeout(None).map_err(io)?;
        let mut rest = self.stream.try_clone().map_err(io)?;
        thread::spawn(move || {
            let mut b = vec![0; 1 << 16];
            while matches!(rest.read(&mut b), Ok(n) if n > 0) {}
        });
        // (A size asked for before the server took the encodings is lost.)
        thread::sleep(Duration::from_secs(1));
        Ok(())
    }

    fn read<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut b = [0; N];
        self.stream.read_exact(&mut b).map_err(|e| e.to_string())?;
        Ok(b)
    }

    fn read_bytes(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut b = Vec::new();
        (&self.stream).take(n as u64).read_to_end(&mut b).map_err(|e| e.to_string())?;
        if b.len() == n { Ok(b) } else { Err("the connection ended".into()) }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stream.write_all(bytes).map_err(|e| e.to_string())
    }

    /// Asks for a screen of `width` by `height`.
    pub fn resize(&mut self, width: u16, height: u16) -> Result<(), String> {
        self.send(&desktop_size(width, height)).map_err(|e| format!("asking for {width}x{height} over VNC: {e}"))
    }
}

/// The connection's end lets the reading thread end, too.
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn encodings(list: &[i32]) -> Vec<u8> {
    let mut m = vec![SET_ENCODINGS, 0];
    m.extend((list.len() as u16).to_be_bytes());
    m.extend(list.iter().flat_map(|e| e.to_be_bytes()));
    m
}

/// SetDesktopSize: the size, and one screen (number 0) that has all of it.
fn desktop_size(width: u16, height: u16) -> Vec<u8> {
    let size = [width.to_be_bytes(), height.to_be_bytes()].concat();
    let mut m = vec![SET_DESKTOP_SIZE, 0];
    m.extend(&size);
    m.extend([1, 0]);
    m.extend([0; 8]);
    m.extend(&size);
    m.extend([0; 4]);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_have_the_protocols_form() {
        assert_eq!(encodings(&[RAW, EXTENDED_DESKTOP_SIZE]), [2, 0, 0, 2, 0, 0, 0, 0, 0xFF, 0xFF, 0xFE, 0xCC]);
        let m = desktop_size(1600, 900);
        assert_eq!(m, [251, 0, 6, 64, 3, 132, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 64, 3, 132, 0, 0, 0, 0]);
    }

    #[test]
    fn a_client_shakes_hands_and_asks_for_a_size() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let served = thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let mut read = |n: usize, answer: &[u8]| {
                let mut b = vec![0; n];
                s.read_exact(&mut b).unwrap();
                s.write_all(answer).unwrap();
                b
            };
            read(0, VERSION);
            assert_eq!(read(12, &[2, 2, 1]), VERSION);
            assert_eq!(read(1, &[0; 4]), [1]);
            let hello = [&[5, 0, 3, 32][..], &[0; 16], &[0, 0, 0, 4], b"QEMU"].concat();
            assert_eq!(read(1, &hello), [1]);
            assert_eq!(read(16, &[]), encodings(&[RAW, DESKTOP_SIZE, EXTENDED_DESKTOP_SIZE]));
            assert_eq!(read(10, &[7; 100_000]), [3, 0, 0, 0, 0, 0, 5, 0, 3, 32]);
            read(24, &[])
        });
        let mut c = Client::connect(port).unwrap();
        c.resize(1024, 768).unwrap();
        assert_eq!(served.join().unwrap(), desktop_size(1024, 768));
    }

    #[test]
    fn a_server_that_wants_a_password_is_refused() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            s.write_all(VERSION).unwrap();
            s.read_exact(&mut [0; 12]).unwrap();
            s.write_all(&[1, 2]).unwrap();
        });
        assert!(Client::connect(port).err().unwrap().contains("password"));
    }
}
