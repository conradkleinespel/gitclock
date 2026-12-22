use std::io::{BufRead, Write};
use tracing::debug;

pub trait Confirmation {
    fn confirm(&self, prompt: &str) -> bool;
}

pub struct StdinConfirmation;

impl Confirmation for StdinConfirmation {
    fn confirm(&self, prompt: &str) -> bool {
        confirm_with(prompt, &mut std::io::stdin().lock(), &mut std::io::stderr())
    }
}

fn confirm_with(prompt: &str, reader: &mut impl BufRead, prompt_out: &mut impl Write) -> bool {
    if let Err(err) = prompt_out
        .write_all(prompt.as_bytes())
        .and_then(|()| prompt_out.flush())
    {
        debug!(error = %err, "Failed to flush confirmation prompt");
    }
    let mut input = String::new();
    match reader.read_line(&mut input) {
        Ok(_) => parse_confirmation_answer(&input),
        Err(err) => {
            debug!(error = %err, "Failed to read confirmation answer");
            false
        }
    }
}

pub(crate) fn parse_confirmation_answer(input: &str) -> bool {
    matches!(input.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor, Read, Write};

    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("read failed"))
        }
    }

    struct FlushFailingWriter;

    impl Write for FlushFailingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("flush failed"))
        }
    }

    fn confirm(input: &str) -> (bool, Vec<u8>) {
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();
        let answer = confirm_with("Replace? [y/N] ", &mut reader, &mut out);
        (answer, out)
    }

    #[test]
    fn confirm_with_accepts_y_and_yes() {
        for input in ["y\n", "Y\n", "yes\n", " YES \n"] {
            let (answer, prompt) = confirm(input);
            assert!(answer, "expected {input:?} to be accepted");
            assert_eq!(prompt, b"Replace? [y/N] ");
        }
    }

    #[test]
    fn confirm_with_rejects_n_empty_and_eof() {
        for input in ["n\n", "\n", "", "ye\n"] {
            let (answer, prompt) = confirm(input);
            assert!(!answer, "expected {input:?} to be rejected");
            assert_eq!(prompt, b"Replace? [y/N] ");
        }
    }

    #[test]
    fn confirm_with_returns_false_on_read_error() {
        let mut reader = BufReader::new(FailingReader);
        let mut out = Vec::new();
        assert!(!confirm_with("Prompt ", &mut reader, &mut out));
        assert_eq!(out, b"Prompt ");
    }

    #[test]
    fn confirm_with_still_reads_after_flush_error() {
        let mut reader = Cursor::new(&b"y\n"[..]);
        let mut out = FlushFailingWriter;
        assert!(confirm_with("Prompt ", &mut reader, &mut out));
    }
}
