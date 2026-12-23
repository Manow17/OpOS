//! A VNC client that asks QEMU for another size of the screen (`Machine`'s
//! `vnc_port`), for [`super::modes`]. Piece 23's.

/// A connection to QEMU's VNC server.
#[allow(dead_code)] // Until piece 23 is merged.
pub struct Client(());

#[allow(dead_code)]
impl Client {
    pub fn connect(_port: u16) -> Result<Client, String> {
        Err("the VNC client is not there yet (piece 23)".into())
    }

    /// Asks for a screen of `width` by `height`.
    pub fn resize(&mut self, _width: u16, _height: u16) -> Result<(), String> {
        Err("the VNC client is not there yet (piece 23)".into())
    }
}
