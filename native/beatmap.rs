//! Reads the text of beatmap files.
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    ops::ControlFlow,
    path::Path,
};

/// Larger files are only read up to here. Real ones stay far below, storyboards included.
const MAX_BYTES: u64 = 64 << 20;

/// Passes the name of its section and every line below it to `visit`, until that breaks.
/// Lines keep their indentation, which groups the commands of a storyboard.
pub(crate) fn sections(
    path: &Path,
    mut visit: impl FnMut(&str, &str) -> ControlFlow<()>,
) -> io::Result<()> {
    let mut reader = BufReader::new(File::open(path)?.take(MAX_BYTES));
    let mut section = String::new();
    let mut raw = Vec::new();
    while reader.read_until(b'\n', &mut raw)? != 0 {
        let line = String::from_utf8_lossy(&raw);
        let line = line.trim_start_matches('\u{feff}').trim_end();
        if let Some(name) = line
            .trim_start()
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
            && !name.is_empty()
            && !name.contains(']')
        {
            section.clear();
            section.push_str(name);
        } else if visit(&section, line).is_break() {
            break;
        }
        raw.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_arrive_with_their_section_until_the_visitor_has_enough() -> io::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        std::fs::write(
            &file,
            b"\xef\xbb\xbfosu file format v14\r\n\r\n[General]\r\n a: \xff \r\n[]\n[Events]\nb\nc",
        )?;
        let mut seen = Vec::new();
        sections(file.path(), |section, line| {
            seen.push(format!("{section}|{line}"));
            if line == "b" {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })?;
        assert_eq!(
            seen,
            [
                "|osu file format v14",
                "|",
                "General| a: \u{fffd}",
                "General|[]",
                "Events|b"
            ]
        );
        assert!(sections(Path::new("missing"), |_, _| ControlFlow::Continue(())).is_err());
        Ok(())
    }
}
