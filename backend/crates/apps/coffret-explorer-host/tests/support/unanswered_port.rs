use std::net::{SocketAddr, TcpListener, TcpStream};

/// A loopback port that nothing listens on, held for as long as this lives, so
/// that a connection to it is refused and no other socket binds it meanwhile.
/// A port read from a listener that was then dropped is free again, and a case
/// running beside this one could start a server on it.
///
/// The port is the near end of a connection this keeps open to a listener of
/// its own. A connection made to it from anywhere else matches no listening
/// socket, and the socket holding it never set `SO_REUSEADDR`.
///
/// Checked on Linux, where CI runs these cases: a connection to the port is
/// refused at once, and a second bind to it fails with `EADDRINUSE` whether or
/// not that socket sets `SO_REUSEADDR`; the same conflict keeps a bind to port
/// 0 from being handed it.
///
/// Not checked on macOS. A connection to the port matches no socket there
/// either, so it should be refused the same way. Whether a socket that sets
/// `SO_REUSEADDR` (as the standard library's listeners do on Unix) can still
/// bind a port held only by a connection is not known; if it can, the port is
/// held there against the other sockets alone. A socket bound and never put to
/// listen would also hold the port, but a BSD kernel may answer a connection to
/// one with a reset or with nothing until the connect times out.
pub struct UnansweredPort {
    address: SocketAddr,
    _near: TcpStream,
    _far: TcpListener,
}

impl UnansweredPort {
    pub fn hold() -> Self {
        let far = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let near = TcpStream::connect(far.local_addr().expect("a bound listener has an address"))
            .expect("a loopback listener takes a connection");
        let address = near
            .local_addr()
            .expect("a connected socket has an address");
        Self {
            address,
            _near: near,
            _far: far,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
}
