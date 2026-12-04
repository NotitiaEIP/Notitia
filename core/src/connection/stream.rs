use super::Broken;

// The socket, cut into messages (docs/adr/0020-lien-entre-appareils.md, rule 26): each is sent behind its length, on two
// bytes, big-endian, from 1 to 65 535. The messages of the opening are the first ones, the frames of the channel the
// rest, and nothing else is read of a version by another.
pub(super) const LENGTH_BYTES: usize = 2;

// What the socket has given and no message is made of yet: at most one message that is not whole, the length with it.
#[derive(Default)]
pub(super) struct Stream {
    buffer: Vec<u8>,
}

impl Stream {
    // The next whole message, taking from `input` what it needs and no more: what is left is for the next call, so that
    // however much the app reads at once, no more than one message is held. None when `input` ends before it does.
    pub fn read(&mut self, input: &mut &[u8]) -> Result<Option<Vec<u8>>, Broken> {
        self.take(input, LENGTH_BYTES);
        let [high, low, ..] = self.buffer[..] else { return Ok(None) };
        let length = usize::from(u16::from_be_bytes([high, low]));
        // Nothing is a message of no byte: the other side is not speaking this protocol.
        if length == 0 {
            return Err(Broken);
        }
        self.take(input, LENGTH_BYTES + length);
        if self.buffer.len() < LENGTH_BYTES + length {
            return Ok(None);
        }
        let message = self.buffer.split_off(LENGTH_BYTES);
        self.buffer.clear();
        Ok(Some(message))
    }

    // Up to `until` bytes of the buffer, from the front of `input`.
    fn take(&mut self, input: &mut &[u8], until: usize) {
        let (taken, left) = input.split_at(until.saturating_sub(self.buffer.len()).min(input.len()));
        self.buffer.extend_from_slice(taken);
        *input = left;
    }
}

// A message of the opening or a frame of the channel, as it goes on the socket. None for one that no length can tell:
// the layers above never make one, and refuse to send it.
pub(super) fn frame(message: &[u8]) -> Result<Vec<u8>, Broken> {
    let length = u16::try_from(message.len()).ok().filter(|length| *length > 0).ok_or(Broken)?;
    let mut framed = Vec::with_capacity(LENGTH_BYTES + message.len());
    framed.extend_from_slice(&length.to_be_bytes());
    framed.extend_from_slice(message);
    Ok(framed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Draw, each_damaged};

    const LONGEST: usize = u16::MAX as usize;

    // What a connection reads from `bytes` given as the socket gives them, `chunk` at a time.
    fn read(bytes: &[u8], chunk: usize) -> Result<Vec<Vec<u8>>, Broken> {
        let mut stream = Stream::default();
        let mut messages = Vec::new();
        for piece in bytes.chunks(chunk.max(1)) {
            let mut input = piece;
            while let Some(message) = stream.read(&mut input)? {
                messages.push(message);
            }
            assert!(input.is_empty(), "a call that gave no message took all it was given");
        }
        Ok(messages)
    }

    fn framed(messages: &[&[u8]]) -> Vec<u8> {
        messages.iter().flat_map(|message| frame(message).unwrap()).collect()
    }

    #[test]
    fn a_message_is_its_length_on_two_bytes_big_endian_then_itself() {
        assert_eq!(frame(b"abc").unwrap(), [0, 3, b'a', b'b', b'c']);
        let long = vec![7; 300];
        assert_eq!(frame(&long).unwrap()[..2], [1, 44]);
    }

    #[test]
    fn a_message_of_no_byte_or_of_more_than_the_length_tells_is_never_framed() {
        assert!(frame(b"").is_err());
        assert!(frame(&vec![0; LONGEST]).is_ok());
        assert!(frame(&vec![0; LONGEST + 1]).is_err());
    }

    #[test]
    fn messages_come_back_whole_whatever_the_socket_cuts() {
        let longest = vec![9; LONGEST];
        let messages: [&[u8]; 4] = [b"a", b"hello", &longest, b"z"];
        let bytes = framed(&messages);
        for chunk in [1, 2, 3, 7, 64, 65_537, bytes.len()] {
            assert_eq!(read(&bytes, chunk).unwrap(), messages.map(<[u8]>::to_vec), "chunk of {chunk}");
        }
    }

    #[test]
    fn every_cut_of_a_stream_gives_the_same_messages() {
        let bytes = framed(&[b"one", b"two two", b"three"]);
        for cut in 0..=bytes.len() {
            let mut stream = Stream::default();
            let mut messages = Vec::new();
            for piece in [&bytes[..cut], &bytes[cut..]] {
                let mut input = piece;
                while let Some(message) = stream.read(&mut input).unwrap() {
                    messages.push(message);
                }
            }
            assert_eq!(messages, [b"one".to_vec(), b"two two".to_vec(), b"three".to_vec()], "cut at {cut}");
        }
    }

    #[test]
    fn a_length_of_zero_is_refused() {
        assert!(read(&[0, 0, 1], 1).is_err());
        assert!(read(&[0], 1).unwrap().is_empty());
        assert!(read(&framed(&[b"ok"])[..], 1).is_ok());
    }

    #[test]
    fn no_more_than_one_message_is_held_whatever_is_given_at_once() {
        let bytes = framed(&[b"first", &vec![5; 40_000], b"last"]);
        let mut stream = Stream::default();
        let mut input = bytes.as_slice();
        let mut most = 0;
        while let Ok(read) = stream.read(&mut input) {
            most = most.max(stream.buffer.len());
            if read.is_none() {
                break;
            }
        }
        assert!(most <= LENGTH_BYTES + LONGEST);
        assert!(input.is_empty());
    }

    #[test]
    fn bytes_drawn_at_random_are_messages_or_refused_never_a_panic() {
        let good = framed(&[b"first", b"second", &[3; 300]]);
        each_damaged(&[&good], 2_000, |bytes| {
            let mut drawn = Draw(bytes.len() as u64);
            let chunk = 1 + drawn.below(70_000);
            let _ = read(bytes, chunk);
        });
    }
}
