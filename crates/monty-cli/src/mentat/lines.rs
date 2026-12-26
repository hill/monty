//! One message a line, from a sender that may never end one.

use std::io::{self, BufRead, Read};

pub enum Line {
    Text(Vec<u8>),
    /// The rest of it has been read past.
    TooLong,
    End,
}

/// Reads past blank lines to the next one with something in it.
pub fn next(input: &mut impl BufRead, most: usize) -> io::Result<Line> {
    loop {
        let mut line = Vec::new();
        let read = match input.by_ref().take(most as u64 + 1).read_until(b'\n', &mut line) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            read => read?,
        };
        if read == 0 {
            return Ok(Line::End);
        }
        if line.len() > most && line.last() != Some(&b'\n') {
            while !input.fill_buf()?.is_empty() {
                let buffered = input.fill_buf()?;
                let end = buffered.iter().position(|b| *b == b'\n');
                let used = end.map_or(buffered.len(), |i| i + 1);
                input.consume(used);
                if end.is_some() {
                    break;
                }
            }
            return Ok(Line::TooLong);
        }
        if !line.trim_ascii().is_empty() {
            return Ok(Line::Text(line));
        }
    }
}

#[test]
fn a_line_too_long_is_dropped_and_the_next_is_read() {
    let mut input = io::Cursor::new(b"\n  \nabcdefgh\nok\n".to_vec());
    assert!(matches!(next(&mut input, 4), Ok(Line::TooLong)));
    assert!(matches!(next(&mut input, 4), Ok(Line::Text(t)) if t == b"ok\n"));
    assert!(matches!(next(&mut input, 4), Ok(Line::End)));
}
