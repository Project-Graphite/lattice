use super::{Agent, codex};
use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct Part {
    pub path: PathBuf,
    pub from: u64,
    pub until: u64,
}

fn built_on(path: &Path) -> io::Result<Option<(String, u64)>> {
    let mut first = Vec::new();
    BufReader::new(File::open(path)?).read_until(b'\n', &mut first)?;
    let first = serde_json::from_slice::<Value>(&first).unwrap_or_default();
    let base = &first["payload"]["history_base"];
    Ok(base["thread_id"]
        .as_str()
        .map(str::to_owned)
        .zip(base["end_byte_offset"].as_u64()))
}

pub fn parts(agent: Agent, transcript: &Path) -> io::Result<Vec<Part>> {
    let mut held = vec![(transcript.to_owned(), u64::MAX)];
    while agent == Agent::Codex
        && let Some((base, length)) = built_on(&held[held.len() - 1].0)?
    {
        held.push((codex::saved(transcript, &base)?, length));
    }
    let mut from = 0;
    let parts = held.into_iter().rev().map(|(path, length)| {
        let part = Part {
            path,
            from,
            until: length.saturating_add(from),
        };
        from = part.until;
        part
    });
    Ok(parts.collect())
}

pub struct Saved {
    parts: Vec<(Part, File)>,
    at: u64,
}

impl Saved {
    pub fn open(agent: Agent, transcript: &Path) -> io::Result<Self> {
        let parts = parts(agent, transcript)?.into_iter();
        let opened = parts.map(|part| File::open(&part.path).map(|file| (part, file)));
        Ok(Self {
            parts: opened.collect::<io::Result<_>>()?,
            at: 0,
        })
    }

    pub fn size(&self) -> io::Result<u64> {
        self.parts
            .last()
            .map_or(Ok(0), |(own, file)| Ok(own.from + file.metadata()?.len()))
    }

    pub fn go_to(&mut self, at: u64) {
        self.at = at;
    }
}

impl Read for Saved {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let here = |(part, _): &&mut (Part, File)| (part.from..part.until).contains(&self.at);
        let Some((part, file)) = self.parts.iter_mut().find(here) else {
            return Ok(0);
        };
        file.seek(SeekFrom::Start(self.at - part.from))?;
        let read = file.take(part.until - self.at).read(into)?;
        self.at += read as u64;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::super::edits::Record;
    use super::super::transcript::{self, Entry};
    use super::*;
    use rusqlite::Connection;
    use serde_json::json;
    use std::fs;

    #[test]
    fn a_codex_copy_is_read_together_with_what_it_was_copied_from() {
        let home = std::env::temp_dir().join(format!("lattice-saved-{}", std::process::id()));
        fs::remove_dir_all(&home).ok();
        fs::create_dir_all(home.join("sessions")).unwrap();
        let database = Connection::open(home.join("state_5.sqlite")).unwrap();
        database
            .execute("CREATE TABLE threads (id, rollout_path)", [])
            .unwrap();
        let said = |second: u32, text: &str| {
            let at = format!("1970-01-01T00:00:{second:02}Z");
            json!({"timestamp": at, "type": "response_item", "payload":
                {"type": "message", "role": "user", "content": [{"text": text}]}})
        };
        let save = |id: &str, base: Value, lines: &[Value]| {
            let path = home.join("sessions").join(format!("{id}.jsonl"));
            let head = json!({"type": "session_meta", "payload": {"history_base": base}});
            let lines = std::iter::once(&head).chain(lines);
            fs::write(
                &path,
                lines.map(|line| format!("{line}\n")).collect::<String>(),
            )
            .unwrap();
            let shown = path.to_string_lossy().into_owned();
            database
                .execute("INSERT INTO threads VALUES (?1, ?2)", [id, shown.as_str()])
                .unwrap();
            path
        };
        let after = |path: &Path, lines: usize| {
            let text = fs::read_to_string(path).unwrap();
            let kept = text.split_inclusive('\n').take(lines);
            kept.map(str::len).sum::<usize>()
        };
        let first = save("a", Value::Null, &[said(1, "One"), said(2, "Two")]);
        let base = json!({"thread_id": "a", "end_byte_offset": after(&first, 2)});
        let second = save("b", base, &[said(3, "Three"), said(4, "Four")]);
        let base = json!({"thread_id": "b", "end_byte_offset": after(&second, 2)});
        let third = save("c", base, &[said(5, "Five")]);
        let read = transcript::read(Agent::Codex, &third, 0).unwrap();
        let said_by = |entries: Vec<Entry>| {
            let texts = entries.into_iter().filter_map(|entry| match entry {
                Entry::User(text) => Some(text),
                _ => None,
            });
            texts.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(said_by(read.entries), "One Three Five");
        assert!(read.places.is_sorted());
        let own = parts(Agent::Codex, &third).unwrap()[2].from;
        assert_eq!(own, (after(&first, 2) + after(&second, 2)) as u64);
        assert_eq!(own + fs::metadata(&third).unwrap().len(), read.read_to);
        let around = transcript::around(Agent::Codex, &third, read.places[1]).unwrap();
        assert_eq!(around.places, read.places);
        let mut record = Record::default();
        record.read_on(Agent::Codex, &third).unwrap();
        let asked = record.asked.iter().map(|asked| asked.at_ms);
        assert_eq!(asked.collect::<Vec<_>>(), [1_000, 3_000, 5_000]);
        let later = format!("{}\n", said(6, "Six"));
        let grown = [fs::read_to_string(&third).unwrap(), later].concat();
        fs::write(&third, grown).unwrap();
        let more = transcript::read(Agent::Codex, &third, read.read_to).unwrap();
        assert!(!more.from_the_start);
        assert_eq!(said_by(more.entries), "Six");
        record.read_on(Agent::Codex, &third).unwrap();
        assert_eq!(record.asked.len(), 4);
        drop(database);
        fs::remove_dir_all(home).unwrap();
    }
}
