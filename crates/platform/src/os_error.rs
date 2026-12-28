//! English text of errors for logs.

use std::error::Error;

/// The text of an error with the system messages in English: Windows gives them
/// in its own language, and the logs are always English.
pub fn english(err: &(dyn Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut next = Some(err);
    while let Some(err) = next {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            if let Some(code) = io.raw_os_error() {
                let english = format!("{} (os error {code})", io.kind());
                text = text.replace(&io.to_string(), &english);
            }
        }
        next = err.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_message_is_replaced_and_other_text_stays() {
        // Code 2 means "not found" on Windows and on Linux.
        let missing = || std::io::Error::from_raw_os_error(2);
        assert_eq!(english(&missing()), "entity not found (os error 2)");
        let plain = anyhow::anyhow!("GitHub answered 403");
        assert_eq!(english(plain.as_ref()), "GitHub answered 403");
        let context = anyhow::Error::new(missing()).context("cannot open the file");
        assert_eq!(english(context.as_ref()), "cannot open the file");
    }
}
