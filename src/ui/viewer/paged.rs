use crate::files;
use crate::theme::ink;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const EVERY: usize = 256;
const WIDTH: usize = 16;
const LONGEST: usize = 2_000;
const MOST_AT_ONCE: u64 = 4 * 1024 * 1024;
const KEPT: usize = 24;

struct Index {
    starts: Vec<u64>,
    rows: usize,
}

pub struct Paged {
    path: PathBuf,
    bytes: bool,
    length: u64,
    index: Option<Index>,
    chunks: HashMap<usize, Vec<SharedString>>,
    asked: HashSet<usize>,
    scroll: UniformListScrollHandle,
    going_to: Option<usize>,
    problem: Option<SharedString>,
    _indexing: Task<()>,
}

fn index(path: &Path) -> io::Result<Index> {
    let mut file = fs::File::open(path)?;
    let mut block = vec![0; 1 << 20];
    let (mut starts, mut lines, mut offset, mut ended) = (vec![0], 0, 0u64, true);
    loop {
        let read = file.read(&mut block)?;
        if read == 0 {
            break;
        }
        for (at, &byte) in block[..read].iter().enumerate() {
            if byte == b'\n' {
                lines += 1;
                if lines % EVERY == 0 {
                    starts.push(offset + at as u64 + 1);
                }
            }
        }
        ended = block[read - 1] == b'\n';
        offset += read as u64;
    }
    Ok(Index {
        starts,
        rows: lines + usize::from(!ended),
    })
}

fn hex(offset: u64, bytes: &[u8]) -> String {
    let mut line = format!("{offset:08X}  ");
    for at in 0..WIDTH {
        match bytes.get(at) {
            Some(byte) => line.push_str(&format!("{byte:02X} ")),
            None => line.push_str("   "),
        }
        if at == 7 {
            line.push(' ');
        }
    }
    line.push(' ');
    line.extend(bytes.iter().map(|&byte| {
        if byte.is_ascii_graphic() || byte == b' ' {
            char::from(byte)
        } else {
            '.'
        }
    }));
    line
}

fn chunk(path: &Path, from: u64, to: u64, bytes: bool) -> io::Result<Vec<SharedString>> {
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut read = Vec::new();
    file.take((to - from).min(MOST_AT_ONCE))
        .read_to_end(&mut read)?;
    Ok(if bytes {
        read.chunks(WIDTH)
            .zip(0..)
            .map(|(part, row)| hex(from + row * WIDTH as u64, part).into())
            .collect()
    } else {
        read.split(|&byte| byte == b'\n')
            .take(EVERY)
            .map(|line| {
                let line = String::from_utf8_lossy(&line[..line.len().min(LONGEST * 4)]);
                line.trim_end_matches('\r')
                    .replace('\t', "    ")
                    .chars()
                    .take(LONGEST)
                    .collect::<String>()
                    .into()
            })
            .collect()
    })
}

impl Paged {
    pub fn new(path: PathBuf, bytes: bool, cx: &mut Context<Self>) -> Self {
        let length = fs::metadata(&path).map_or(0, |metadata| metadata.len());
        let reading = path.clone();
        let counting = cx.background_spawn(async move {
            if bytes {
                Ok(Index {
                    starts: Vec::new(),
                    rows: length.div_ceil(WIDTH as u64) as usize,
                })
            } else {
                index(&reading)
            }
        });
        let indexing = cx.spawn(async move |this, cx| {
            let counted = counting.await;
            this.update(cx, |this, cx| {
                match counted {
                    Ok(index) => this.index = Some(index),
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                if let Some(line) = this.going_to.take() {
                    this.go_to(line as u32, cx);
                }
                cx.notify();
            })
            .ok();
        });
        Self {
            path,
            bytes,
            length,
            index: None,
            chunks: HashMap::new(),
            asked: HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            going_to: None,
            problem: None,
            _indexing: indexing,
        }
    }

    pub fn go_to(&mut self, line: u32, cx: &mut Context<Self>) {
        match &self.index {
            Some(index) => {
                let row = (line.saturating_sub(1) as usize).min(index.rows.saturating_sub(1));
                self.scroll.scroll_to_item(row, ScrollStrategy::Center);
                cx.notify();
            }
            None => self.going_to = Some(line as usize),
        }
    }

    fn row(&mut self, row: usize, cx: &mut Context<Self>) -> SharedString {
        let which = row / EVERY;
        if let Some(lines) = self.chunks.get(&which) {
            return lines.get(row % EVERY).cloned().unwrap_or_default();
        }
        if self.asked.insert(which)
            && let Some(index) = &self.index
        {
            let span = (EVERY * WIDTH) as u64;
            let (from, to) = if self.bytes {
                let from = which as u64 * span;
                (from, (from + span).min(self.length))
            } else {
                (
                    index.starts.get(which).copied().unwrap_or(self.length),
                    index.starts.get(which + 1).copied().unwrap_or(self.length),
                )
            };
            let (path, bytes) = (self.path.clone(), self.bytes);
            let reading = cx.background_spawn(async move { chunk(&path, from, to, bytes) });
            cx.spawn(async move |this, cx| {
                let read = reading.await;
                this.update(cx, |this, cx| {
                    if this.chunks.len() >= KEPT {
                        let far = this
                            .chunks
                            .keys()
                            .copied()
                            .max_by_key(|key| key.abs_diff(which));
                        if let Some(far) = far {
                            this.chunks.remove(&far);
                            this.asked.remove(&far);
                        }
                    }
                    match read {
                        Ok(lines) => {
                            this.chunks.insert(which, lines);
                        }
                        Err(error) => this.problem = Some(error.to_string().into()),
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        SharedString::default()
    }
}

impl Render for Paged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let rows = self.index.as_ref().map_or(0, |index| index.rows);
        let megabytes = self.length as f64 / 1_048_576.;
        let told = self.problem.clone().unwrap_or_else(|| {
            match (&self.index, self.bytes) {
                (None, _) => format!("Reading {}", files::name(&self.path)),
                (Some(_), true) => format!("Read only. Not a text file, {megabytes:.1} MB."),
                (Some(_), false) => {
                    format!("Read only. {rows} lines, {megabytes:.1} MB, too large to edit.")
                }
            }
            .into()
        });
        let numbered = !self.bytes;
        let digits = rows.max(1).ilog10() as f32 + 1.;
        v_flex()
            .size_full()
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(told),
            )
            .child(
                uniform_list(
                    "paged",
                    rows,
                    cx.processor(
                        move |this: &mut Self, shown: std::ops::Range<usize>, _, cx| {
                            shown
                                .map(|row| {
                                    let text = this.row(row, cx);
                                    gpui_kit::component::h_flex()
                                        .h(px(19.))
                                        .px_3()
                                        .gap_3()
                                        .whitespace_nowrap()
                                        .children(numbered.then(|| {
                                            div()
                                                .w(px(digits * 8. + 4.))
                                                .flex()
                                                .justify_end()
                                                .flex_shrink_0()
                                                .text_color(ink.faint)
                                                .child((row + 1).to_string())
                                        }))
                                        .child(text)
                                })
                                .collect::<Vec<_>>()
                        },
                    ),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(13.)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{chunk, hex, index};
    use std::fs;

    #[test]
    fn lines_are_found_from_a_sparse_index_and_bytes_read_as_hex() {
        let file = std::env::temp_dir().join(format!("lattice-paged-{}", std::process::id()));
        let text: String = (0..600).map(|line| format!("line {line}\n")).collect();
        fs::write(&file, &text).unwrap();
        let found = index(&file).unwrap();
        assert_eq!((found.rows, found.starts.len()), (600, 3));
        let part = chunk(&file, found.starts[2], text.len() as u64, false).unwrap();
        assert_eq!(part[0], "line 512");
        assert!(hex(16, b"A\0").starts_with("00000010  41 00 "));
        assert!(hex(16, b"A\0").ends_with(" A."));
        fs::remove_file(file).unwrap();
    }
}
