use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};

pub struct Tree(u32);

impl Tree {
    pub fn end(&self) {
        unsafe { libc::kill(-(self.0 as i32), libc::SIGKILL) };
    }
}

pub struct Running {
    child: Child,
    tree: Tree,
}

impl Running {
    pub fn errors(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.tree.end();
        let _ = self.child.wait();
    }
}

pub fn start(
    program: &Path,
    args: &[String],
    folder: &Path,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    start_with(program, args, folder, Stdio::null())
}

pub fn start_with(
    program: &Path,
    args: &[String],
    folder: &Path,
    errors: Stdio,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    let mut command = Command::new(program);
    command.args(args).current_dir(folder);
    start_command(command, errors)
}

pub fn start_command(
    mut command: Command,
    errors: Stdio,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    let (mut child, tree) = start_tree(
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors),
    )?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        unreachable!("both were asked for as pipes");
    };
    Ok((Running { child, tree }, input, output))
}

pub fn start_tree(command: &mut Command) -> io::Result<(Child, Tree)> {
    let child = command.process_group(0).spawn()?;
    let tree = Tree(child.id());
    Ok((child, tree))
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
