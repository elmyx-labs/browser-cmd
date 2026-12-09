//! Text a command takes from the caller's environment or a file instead of
//! its arguments, so a password is never in the process list or a shell history.

use crate::{Error, Result};

/// What `env=NAME` or `file=PATH` names, read in this process, with the name
/// to say it by; none for a word that is the text itself. A file's one
/// trailing line break is not part of it.
pub(crate) fn named(word: &str) -> Result<Option<(String, String)>> {
    if let Some(name) = word.strip_prefix("env=") {
        let text = std::env::var(name)
            .map_err(|_| Error::Config(format!("the environment variable {name} is not set")))?;
        return Ok(Some((text, name.to_owned())));
    }
    if let Some(path) = word.strip_prefix("file=") {
        let text = std::fs::read_to_string(path)
            .map_err(|error| Error::Config(format!("cannot read the file {path}: {error}")))?;
        return Ok(Some((text.strip_suffix('\n').unwrap_or(&text).to_owned(), path.to_owned())));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn text_comes_from_the_variable_or_file_named_and_a_missing_one_is_named() {
        let path = std::env::var("PATH").unwrap();
        assert_eq!(named("env=PATH").unwrap(), Some((path, "PATH".into())));
        let missing = named("env=BROWSER_CMD_TEST_NO_SUCH_VARIABLE").unwrap_err().to_string();
        assert!(missing.contains("BROWSER_CMD_TEST_NO_SUCH_VARIABLE is not set"), "{missing}");

        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("password.txt");
        std::fs::write(&file, "hunter2\n").unwrap();
        let word = format!("file={}", file.display());
        assert_eq!(named(&word).unwrap(), Some(("hunter2".into(), file.display().to_string())));
        let unreadable = named("file=/no/such/file").unwrap_err().to_string();
        assert!(unreadable.contains("cannot read the file /no/such/file"), "{unreadable}");

        assert_eq!(named("hunter2").unwrap(), None);
    }
}
