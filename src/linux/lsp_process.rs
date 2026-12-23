use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        unsafe { libc::kill(-(self.0.id() as i32), libc::SIGKILL) };
        let _ = self.0.wait();
    }
}

pub fn start(
    program: &Path,
    args: &[String],
    folder: &Path,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        unreachable!("both were asked for as pipes");
    };
    Ok((Running(child), input, output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    #[test]
    fn dropping_a_server_stops_what_it_started_too() {
        let args = ["-c", "sleep 60 & echo ready; wait"].map(str::to_owned);
        let (running, _input, mut output) =
            start(Path::new("sh"), &args, &std::env::temp_dir()).unwrap();
        let mut ready = [0; 5];
        output.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"ready");
        let started = Instant::now();
        drop(running);
        output.read_to_end(&mut Vec::new()).unwrap();
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
