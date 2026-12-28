//! What our D-Bus library cannot do.

/// An error message without a text. `rustbus` 0.19 leaves out the name, and the
/// bus closes the connection for that.
/// `to` is the serial and the sender of the call.
pub fn refusal(to: (u32, Option<&str>), name: &str, serial: u32) -> Vec<u8> {
    fn align(bytes: &mut Vec<u8>) {
        bytes.resize(bytes.len().next_multiple_of(8), 0);
    }
    fn text(bytes: &mut Vec<u8>, code: u8, text: &str) {
        align(bytes);
        bytes.extend([code, 1, b's', 0]);
        bytes.extend((text.len() as u32).to_le_bytes());
        bytes.extend(text.as_bytes());
        bytes.push(0);
    }
    // Fields: the name, what this answers, and for whom. They begin at a
    // multiple of eight, as the whole message does.
    let mut fields = Vec::new();
    text(&mut fields, 4, name);
    align(&mut fields);
    fields.extend([5, 1, b'u', 0]);
    fields.extend(to.0.to_le_bytes());
    if let Some(sender) = to.1 {
        text(&mut fields, 6, sender);
    }
    // Little endian, an error, nothing to answer, version 1, and no body.
    let mut bytes = vec![b'l', 3, 1, 1, 0, 0, 0, 0];
    bytes.extend(serial.to_le_bytes());
    bytes.extend((fields.len() as u32).to_le_bytes());
    bytes.extend(fields);
    align(&mut bytes);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_a_message_of_the_bus() {
        let bytes = refusal((7, Some(":1.42")), "org.example.No", 9);
        assert_eq!(bytes.len() % 8, 0);
        assert_eq!(bytes[..12], [b'l', 3, 1, 1, 0, 0, 0, 0, 9, 0, 0, 0]);
        // One byte, a signature, the length and the text, which ends with zero.
        assert_eq!(bytes[16..24], [4, 1, b's', 0, 14, 0, 0, 0]);
        assert_eq!(&bytes[24..39], b"org.example.No\0");
        assert_eq!(bytes[40..48], [5, 1, b'u', 0, 7, 0, 0, 0]);
        assert_eq!(bytes[48..56], [6, 1, b's', 0, 5, 0, 0, 0]);
        assert_eq!(refusal((7, None), "a.b", 9).len() % 8, 0);
    }
}
