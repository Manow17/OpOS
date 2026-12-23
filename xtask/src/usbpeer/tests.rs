//! The devices against a client that plays QEMU's side of the protocol.

use super::redir::{self, Packet, Setup};
use super::*;
use std::net::TcpStream;
use std::time::Duration;

#[test]
fn specs_become_actions() {
    use Control::*;
    let all = parse("pad0:a:down pad0:lx:-32768 pad1:rt:255 pad1:unplug pad1:b pad8:stall:out:3 pad2:raw:01fF pad2:hang:control").unwrap();
    let want = [
        (0, Action::Report(vec![Button(0x1000, true), LeftX(-32768)])),
        (1, Action::Report(vec![RightTrigger(255)])),
        (1, Action::Unplug),
        (1, Action::Report(vec![Button(0x2000, true)])),
        (1, Action::Report(vec![Button(0x2000, false)])),
        (8, Action::Stall(false, 3)),
        (2, Action::Raw(vec![1, 255])),
        (2, Action::Hang(true)),
    ];
    assert_eq!(all, want);
    // A press and what follows it are not one report.
    assert_eq!(parse("pad0:a pad0:b:down").unwrap().len(), 3);
    for bad in ["pad9:a", "pad:a", "a:down", "pad0", "pad0:lx:32768", "pad0:lt:-1", "pad0:c", "pad0:a:left", "pad0:raw:123", "pad0:stall:up", "pad0:stall:out:0"] {
        assert!(parse(bad).is_err(), "{bad:?} was accepted");
    }
    assert!(Pads::takes("pad0:a") && !Pads::takes("dev:usb-kbd key:a") && !Pads::takes("padding"));
    assert_eq!(parse_question("[x] OPOS-USBPEER pad0:outs\r"), Some("pad0:outs"));
}

/// QEMU's side.
struct Qemu(TcpStream);

impl Qemu {
    fn connect(d: &Device) -> Qemu {
        let s = TcpStream::connect(("127.0.0.1", d.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut q = Qemu(s);
        assert_eq!(redir::read(&mut q.0, false).unwrap().body, redir::hello());
        redir::write(&mut q.0, false, redir::HELLO, 0, &redir::hello()).unwrap();
        q
    }

    fn send(&mut self, kind: u32, id: u64, body: &[u8]) {
        redir::write(&mut self.0, true, kind, id, body).unwrap();
    }

    fn next(&mut self, kind: u32) -> Packet {
        let p = redir::read(&mut self.0, true).unwrap();
        assert_eq!(p.kind, kind, "{p:?}");
        p
    }

    fn control(&mut self, id: u64, setup: [u8; 10], data: &[u8]) -> Packet {
        self.send(redir::CONTROL_PACKET, id, &[&setup[..], data].concat());
        self.next(redir::CONTROL_PACKET)
    }

    /// The device appears and is configured.
    fn configure(&mut self) {
        self.next(redir::INTERFACE_INFO);
        self.next(redir::EP_INFO);
        self.next(redir::DEVICE_CONNECT);
        self.send(redir::SET_CONFIGURATION, 1, &[1]);
        assert_eq!(self.next(redir::CONFIGURATION_STATUS).body, [0, 1]);
    }

    /// Asks for a report, as QEMU does for the guest's next transfer.
    fn poll(&mut self) {
        self.send(redir::BULK_PACKET, 2, &[0x81, 0, 64, 0, 0, 0, 0, 0, 0, 0]);
    }

    fn report(&mut self) -> Vec<u8> {
        self.poll();
        let b = self.next(redir::BULK_PACKET).body;
        assert_eq!((b[0], b[1], usize::from(b[2])), (0x81, 0, b.len() - 10));
        b[10..].to_vec()
    }
}

#[test]
fn a_pad_is_plugged_read_and_unplugged() {
    let pads = Pads::listen().unwrap();
    assert!(pads.qemu_args()[3].starts_with("usb-redir,id=pad0,bus=xhci.0,port=6,chardev=pad0-link"));
    let mut q = Qemu::connect(&pads.0[0]);
    pads.inject("pad0:plug:hid").unwrap();
    assert!(pads.inject("pad0:plug:hid").is_err() && pads.inject("pad1:a").is_err());
    let info = q.next(redir::INTERFACE_INFO).body;
    assert_eq!((info.len(), info[0], info[4 + 32]), (132, 1, 3));
    let eps = q.next(redir::EP_INFO).body;
    assert_eq!((eps.len(), eps[0], eps[1], eps[17], eps[32 + 17], eps[96 + 34]), (160, 0, 255, 2, 1, 64));
    assert_eq!(q.next(redir::DEVICE_CONNECT).body, [1, 0, 0, 0, 9, 0x12, 1, 0, 0, 1]);
    // Descriptors, cut at the length asked for, and what it does not have.
    let get = |kind: u8, n: u8, len: u8| [0x80, 6, 0x80, 0, n, kind, 0, 0, len, 0];
    let p = q.control(9, get(1, 0, 8), &[]);
    assert_eq!(p.body[0], 0x80, "QEMU takes data only from an IN endpoint");
    assert_eq!((p.id, p.body[3], p.body[8], &p.body[10..]), (9, 0, 8, &[18, 1, 0, 2, 0, 0, 0, 64][..]));
    assert_eq!(q.control(10, get(3, 1, 255), &[]).body[10..14], [20, 3, b'O', 0]);
    assert_eq!(q.control(11, get(3, 3, 255), &[]).body[3], 4);
    let report = q.control(12, [0x80, 6, 0x81, 0, 0, 0x22, 0, 0, 255, 0], &[]).body;
    assert_eq!(report[10..], pad::model("hid").unwrap().describe().report[..]);
    // Of the reports made before anyone polls, the last one is kept.
    pads.inject("pad0:x").unwrap();
    pads.inject("pad0:x:down").unwrap();
    assert_eq!(q.report()[..3], [1, 0, 8]);
    pads.inject("pad0:x:up pad0:left:down pad0:lx:-1 pad0:burst:3").unwrap();
    assert_eq!(q.report()[..5], [0, 0, 6, 0xFF, 0xFF]);
    assert_eq!([q.report()[3], q.report()[3], q.report()[3]], [1, 2, 0xFF]);
    // Halted until the host clears it, then a failed transaction. Requests
    // come before their answers here, and one is cancelled.
    q.poll();
    pads.inject("pad0:stall:in pad0:neutral pad0:fail:in").unwrap();
    assert_eq!(q.next(redir::BULK_PACKET).body[..4], [0x81, 4, 0, 0]);
    q.poll();
    assert_eq!(q.next(redir::BULK_PACKET).body[1], 4);
    assert_eq!(q.control(13, [0, 1, 2, 0, 0, 0, 0x81, 0, 0, 0], &[]).body[3], 0);
    assert_eq!(q.report()[..3], [0, 0, 8]);
    q.poll();
    assert_eq!(q.next(redir::BULK_PACKET).body[1], 3);
    q.poll();
    q.send(redir::CANCEL_DATA_PACKET, 2, &[]);
    assert_eq!(q.next(redir::BULK_PACKET).body[1], 1);
    assert_eq!(pads.answer("pad0:halts").unwrap(), "usbpeer: 1 |1");
    assert_eq!(pads.reports(), 6);
    // Away, and back only after QEMU said it saw it go.
    pads.inject("pad0:unplug").unwrap();
    q.next(redir::DEVICE_DISCONNECT);
    q.send(redir::DEVICE_DISCONNECT_ACK, 0, &[]);
    pads.inject("pad0:plug:old").unwrap();
    q.configure();
}

#[test]
fn output_packets_are_kept_stalled_and_held() {
    let pads = Pads::listen().unwrap();
    let mut q = Qemu::connect(&pads.0[3]);
    pads.inject("pad3:plug:ds4").unwrap();
    q.configure();
    let mut rumble = vec![0; 32];
    rumble[..6].copy_from_slice(&[5, 1, 0, 0, 1, 2]);
    let packet = [&[2, 0, 32, 0, 0, 0, 0, 0, 0, 0][..], &rumble].concat();
    q.send(redir::BULK_PACKET, 5, &packet);
    let p = q.next(redir::BULK_PACKET);
    assert_eq!((p.id, p.body), (5, packet[..10].to_vec()));
    assert_eq!(pads.answer("pad3:rumble:514:257").unwrap(), "usbpeer: 514 257 |7");
    assert_eq!(pads.check("pad3:rumble:514:257 = 514 257"), Ok(()));
    assert!(pads.check("pad3:rumble = 0 0").is_err_and(|e| e.contains("514 257")));
    assert!(pads.check("pad3:rumble").is_err() && pads.check("pad3:lights = 1").is_err());
    assert_eq!(pads.answer("pad3:out:0").unwrap(), format!("usbpeer: 2 {} |66", to_hex(&rumble)));
    pads.inject("pad3:stall:out:2").unwrap();
    for want in [4, 4, 0] {
        q.send(redir::BULK_PACKET, 6, &packet);
        assert_eq!(q.next(redir::BULK_PACKET).body[1], want);
    }
    // Held ones are answered at the end of the fault, or cancelled.
    pads.inject("pad3:hang:out").unwrap();
    q.send(redir::BULK_PACKET, 7, &packet);
    q.send(redir::BULK_PACKET, 8, &packet);
    q.send(redir::CANCEL_DATA_PACKET, 7, &[]);
    let p = q.next(redir::BULK_PACKET);
    assert_eq!((p.id, p.body[1]), (7, 1));
    assert_eq!(pads.answer("pad3:outs").unwrap(), "usbpeer: 2 |1");
    pads.inject("pad3:resume:out").unwrap();
    let p = q.next(redir::BULK_PACKET);
    assert_eq!((p.id, p.body[1]), (8, 0));
    assert_eq!(pads.answer("pad3:outs").unwrap(), "usbpeer: 3 |1");
    // SET_REPORT on the control pipe counts too, from endpoint 0.
    let setup = [0, 9, 0x21, 0, 5, 2, 0, 0, 32, 0];
    assert_eq!(q.control(20, setup, &rumble).body, Setup::parse(&setup).unwrap().answer(redir::Status::Success, &[]));
    assert!(pads.answer("pad3:out:3").unwrap().starts_with("usbpeer: 0 0501"));
    // QEMU goes: questions that would wait say so.
    drop(q);
    assert!(pads.answer("pad3:out:9").is_err());
}
