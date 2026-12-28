//! What a person at a browser does with a consent page.

use std::io::{Read, Write};
use std::net::TcpStream;

use crate::stub_bucket::decoded;

/// Grants the consent `url` asks for, and is sent back to the loopback redirect
/// it names, carrying a code and the state.
pub fn grant(url: &str) {
    send_back(url, "code=stub-code");
}

/// Refuses the consent `url` asks for, and is sent back carrying that instead.
pub fn decline(url: &str) {
    send_back(url, "error=access_denied");
}

/// Sends the browser back to the redirect `url` names with `answer` and the
/// state.
///
/// On a thread of its own, because the flow calls this before it waits for the
/// redirect and must get the call back to go on to waiting. The connection is
/// queued by the listener the flow bound before it built the URL, so nothing
/// here races the wait.
fn send_back(url: &str, answer: &str) {
    let param = |name: &str| {
        url.split_once('?')
            .into_iter()
            .flat_map(|(_, query)| query.split('&'))
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_owned())
            .unwrap_or_else(|| panic!("a consent URL carries {name}"))
    };
    let redirect = decoded(&param("redirect_uri"));
    let address = redirect
        .strip_prefix("http://")
        .expect("a redirect URI is a loopback address")
        .to_owned();
    // As the URL spells it, which is how it has to be spelled in the request.
    let state = param("state");
    let request = format!("GET /?{answer}&state={state} HTTP/1.1\r\nHost: {address}\r\n\r\n");

    std::thread::spawn(move || {
        let mut stream =
            TcpStream::connect(&address).expect("the flow is listening for the redirect");
        stream
            .write_all(request.as_bytes())
            .expect("the redirect can be sent");
        // The completion page, which a browser would show; read so the flow's
        // answer is not written into a connection nobody reads.
        let mut page = Vec::new();
        let _ = stream.read_to_end(&mut page);
    });
}
