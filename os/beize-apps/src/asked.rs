//! What an app asks for by name, and whether that is on the internet
//! (`beize-app-names`). systemd-resolved answers more than that, to whoever
//! asks: what this computer is called, its number and the router's in the
//! network at home, and the names the router gives its devices.

#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// For resolved, as it came.
    Internet,
    /// Not there: the answer that says so.
    Nowhere(Vec<u8>),
}

/// The header of a message (RFC 1035 §4.1.1).
const HEADER: usize = 12;
/// The answer is one, recursion was asked for and is there, no such name.
const NO_SUCH_NAME: [u8; 2] = [0x81, 0x83];

/// None: not one plain question, which nobody answers.
pub fn asked(message: &[u8]) -> Option<Asked> {
    let header = message.get(..HEADER)?;
    // A question (QR 0) of the ordinary kind (OPCODE 0), and one.
    if header[2] & 0xf8 != 0 || header[4..6] != [0, 1] {
        return None;
    }
    let mut labels: Vec<Vec<u8>> = Vec::new();
    let mut at = HEADER;
    loop {
        let length = usize::from(*message.get(at)?);
        at += 1;
        if length == 0 {
            break;
        }
        // Longer is none: a question has no name before it to point at.
        if length > 63 {
            return None;
        }
        labels.push(message.get(at..at + length)?.to_ascii_lowercase());
        at += length;
    }
    // Its type and class.
    let question = message.get(HEADER..at + 4)?;
    if on_the_internet(&labels) {
        return Some(Asked::Internet);
    }
    let mut answer = header[..2].to_vec();
    answer.extend(NO_SUCH_NAME);
    answer.extend([0, 1, 0, 0, 0, 0, 0, 0]);
    answer.extend(question);
    Some(Asked::Nowhere(answer))
}

fn on_the_internet(labels: &[Vec<u8>]) -> bool {
    let labels: Vec<&[u8]> = labels.iter().map(Vec::as_slice).collect();
    match labels[..] {
        // The root, and the program's own computer.
        [] | [.., b"localhost"] => true,
        // `_outbound`, `_gateway`, this computer's name, a device at home.
        [_] => false,
        // Whose number an address is: this computer's name, a device's. The
        // one name there that programs need finds an internet without IPv4
        // (RFC 7050).
        [b"ipv4only", b"arpa"] => true,
        [.., b"arpa"] => false,
        // Asked of everyone in the network at home (RFC 6762).
        [.., b"local"] => false,
        _ => true,
    }
}

/// Every message is one question or none, and what is answered is one.
#[doc(hidden)]
pub fn fuzz_asked(message: &[u8]) {
    if let Some(Asked::Nowhere(answer)) = asked(message) {
        assert!(answer.len() <= message.len() && answer[..2] == message[..2]);
        assert!(answer[HEADER..] == message[HEADER..answer.len()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(name: &str) -> Vec<u8> {
        let mut message = vec![0xbe, 0x12, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.').filter(|l| !l.is_empty()) {
            message.push(u8::try_from(label.len()).unwrap());
            message.extend(label.as_bytes());
        }
        message.extend([0, 0, 1, 0, 1]);
        message
    }

    #[test]
    fn names_on_the_internet_go_on() {
        for name in [
            "example.org",
            "WWW.Example.org",
            "",
            "localhost",
            "app.localhost",
            "ipv4only.arpa",
            "_https._tcp.example.org",
            "arpa.example.org",
        ] {
            assert_eq!(asked(&question(name)), Some(Asked::Internet), "{name}");
        }
    }

    #[test]
    fn what_is_at_home_is_nowhere() {
        for name in [
            "_outbound",
            "_GATEWAY",
            "joes-computer",
            "2.0.0.127.in-addr.arpa",
            "15.2.0.10.IN-ADDR.ARPA",
            "8.b.d.0.1.0.0.2.ip6.arpa",
            "resolver.arpa",
            "printer.local",
        ] {
            let message = question(name);
            let Some(Asked::Nowhere(answer)) = asked(&message) else {
                panic!("{name} goes on");
            };
            assert_eq!(answer[..4], [0xbe, 0x12, 0x81, 0x83]);
            assert_eq!(answer[HEADER..], message[HEADER..]);
        }
    }

    #[test]
    fn a_dot_within_a_label_hides_nothing() {
        // One label "a.example": no name of two.
        let mut message = question("");
        message.truncate(HEADER);
        message.push(9);
        message.extend(b"a.example");
        message.extend([0, 0, 1, 0, 1]);
        assert!(matches!(asked(&message), Some(Asked::Nowhere(_))));
    }

    #[test]
    fn what_is_no_question_is_dropped() {
        let good = question("example.org");
        for cut in 0..good.len() {
            assert_eq!(asked(&good[..cut]), None, "{cut}");
        }
        let with = |at: usize, byte: u8| {
            let mut message = good.clone();
            message[at] = byte;
            asked(&message)
        };
        // An answer, another kind, two questions, a pointer for a name.
        for (at, byte) in [(2, 0x81), (2, 0x29), (5, 2), (5, 0), (HEADER, 0xc0)] {
            assert_eq!(with(at, byte), None, "{at}: {byte:x}");
        }
    }
}
