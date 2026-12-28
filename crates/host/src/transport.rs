//! Getting to a machine.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use zbus::connection::Builder;

use crate::command::own;
use crate::outside::Outside;
use crate::ssh::Ssh;
use crate::systemd::Systemd;
use crate::{Cmd, Error, Output, Result, SshHost, SshProblem};

/// Time for one call to systemd. Reloading runs every generator, so this is
/// generous.
const BUS_CALL: Duration = Duration::from_secs(60);
const BUS_CONNECT: Duration = Duration::from_secs(20);

/// The way to a machine. Cheap to clone.
#[derive(Debug, Clone)]
pub enum Transport {
    Local,
    Ssh(Arc<Ssh>),
    /// This machine, for a program in a container.
    Outside(Arc<Outside>),
}

impl Transport {
    /// For a program in a container that has the user's bus, but nothing else of
    /// the machine. `folder` is for the files of what runs. It has to be the same
    /// folder inside and outside, and used by nobody else.
    pub async fn outside(folder: PathBuf) -> Result<Self> {
        let outside = Outside::new(Systemd::connect(&Self::Local).await?, folder)?;
        Ok(Self::Outside(Arc::new(outside)))
    }

    pub fn ssh(host: SshHost) -> Result<Self> {
        Ok(Self::Ssh(Arc::new(Ssh::new(host)?)))
    }

    /// Runs a command and waits for it. An exit code other than 0 is an
    /// [`Error::Failed`].
    pub async fn run(&self, cmd: Cmd) -> Result<Output> {
        let what = cmd.what.clone();
        let out = self.output(cmd).await?;
        if out.code == 0 {
            return Ok(out);
        }
        let message = out.stderr.trim();
        Err(Error::Failed {
            what,
            code: out.code,
            message: match message {
                "" => format!("exit code {}", out.code),
                m => m.to_string(),
            },
        })
    }

    /// Like [`run`](Self::run), for commands whose exit code means something.
    ///
    /// Giving up after the timeout doesn't stop what is running on a remote
    /// machine.
    pub async fn output(&self, cmd: Cmd) -> Result<Output> {
        if let Self::Outside(outside) = self {
            return outside.output(cmd).await;
        }
        let (what, after) = (cmd.what.clone(), cmd.timeout);
        tokio::time::timeout(after, self.collect(cmd))
            .await
            .unwrap_or(Err(Error::Timeout { what, after }))
    }

    async fn collect(&self, cmd: Cmd) -> Result<Output> {
        let mut child = self.spawn()?;
        let script = cmd.text();
        let send = async {
            // Fails if the other side is gone, which the exit code will say.
            let _ = child.stdin.write_all(script.as_bytes()).await;
            drop(child.stdin);
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        // All at once: any of the three can fill up and wait for another.
        let (_, out, err) = tokio::join!(
            send,
            child.stdout.read_to_end(&mut stdout),
            child.stderr.read_to_end(&mut stderr),
        );
        let status = async {
            out?;
            err?;
            child.process.wait().await
        };
        let status = status.await.map_err(|source| self.cannot_spawn(source))?;
        let stderr = own(&String::from_utf8_lossy(&stderr)).to_string();
        match status.code() {
            Some(255) if self.is_ssh() => Err(Error::Ssh(SshProblem::from_stderr(&stderr))),
            code => Ok(Output {
                // No code means a signal, which nothing here sends.
                code: code.unwrap_or(254),
                stdout,
                stderr,
            }),
        }
    }

    /// Runs a command that keeps talking, such as `journalctl -f`. It ends
    /// when the result is dropped. The command's timeout isn't used.
    pub async fn stream(&self, cmd: Cmd) -> Result<Lines> {
        let mut child = self.spawn()?;
        let script = cmd.stream_text();
        let sent = child.stdin.write_all(script.as_bytes()).await;
        sent.map_err(|source| self.cannot_spawn(source))?;
        Ok(Lines {
            what: cmd.what,
            ssh: self.is_ssh(),
            lines: BufReader::new(child.stdout).lines(),
            stderr: read_all(child.stderr),
            process: child.process,
            _stdin: child.stdin,
        })
    }

    /// Connects to the user's systemd.
    pub async fn bus(&self) -> Result<Bus> {
        let (builder, link) = match self {
            Self::Local | Self::Outside(_) => (Builder::session()?, None),
            Self::Ssh(ssh) => {
                let (stream, link) = BusLink::open(ssh)?;
                (Builder::unix_stream(stream), Some(link))
            }
        };
        let build = builder.method_timeout(BUS_CALL).build();
        let what = "connecting to systemd";
        let error = match tokio::time::timeout(BUS_CONNECT, build).await {
            Ok(Ok(connection)) => return Ok(Bus { connection, link }),
            Ok(Err(e)) => Error::Bus(e),
            Err(_) => Error::Timeout {
                what: what.to_string(),
                after: BUS_CONNECT,
            },
        };
        // D-Bus only knows that nobody answered. ssh knows why.
        match link {
            Some(link) => Err(link.why().await.unwrap_or(error)),
            None => Err(error),
        }
    }

    /// Ends the connection that calls share. Call it when done with a machine.
    pub async fn close(&self) {
        if let Self::Ssh(ssh) = self {
            ssh.close().await;
        }
    }

    fn is_ssh(&self) -> bool {
        matches!(self, Self::Ssh(_))
    }

    fn cannot_spawn(&self, source: std::io::Error) -> Error {
        Error::Spawn {
            program: if self.is_ssh() { "ssh" } else { "sh" },
            source,
        }
    }

    fn spawn(&self) -> Result<Running> {
        let mut cmd = match self {
            Self::Local => {
                let mut cmd = Command::new("sh");
                cmd.arg("-s");
                cmd
            }
            Self::Ssh(ssh) => ssh.command("exec sh -s"),
            Self::Outside(_) => {
                let source = std::io::Error::other("not from inside a container");
                return Err(self.cannot_spawn(source));
            }
        };
        let mut process = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|source| self.cannot_spawn(source))?;
        let pipes = (
            process.stdin.take(),
            process.stdout.take(),
            process.stderr.take(),
        );
        let (Some(stdin), Some(stdout), Some(stderr)) = pipes else {
            return Err(self.cannot_spawn(std::io::Error::other("no pipes")));
        };
        Ok(Running {
            process,
            stdin,
            stdout,
            stderr,
        })
    }
}

struct Running {
    process: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: ChildStderr,
}

/// Everything a process says on standard error, once it has ended.
type Said = Shared<BoxFuture<'static, String>>;

fn read_all(mut stderr: ChildStderr) -> Said {
    // A task, so that a talkative process never waits for a reader. It ends
    // with the process, which is killed when its owner is dropped.
    let task = tokio::spawn(async move {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text).await;
        String::from_utf8_lossy(&text).into_owned()
    });
    task.map(Result::unwrap_or_default).boxed().shared()
}

/// The output of [`Transport::stream`], line by line.
#[derive(Debug)]
pub struct Lines {
    what: String,
    ssh: bool,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
    stderr: Said,
    process: Child,
    /// Closing it is what tells the other side to stop.
    _stdin: ChildStdin,
}

impl Lines {
    /// The next line. `None` when the command has ended by itself. Safe to use
    /// in `select!`.
    pub async fn next(&mut self) -> Result<Option<String>> {
        let line = self.lines.next_line().await;
        if let Ok(Some(line)) = line {
            return Ok(Some(line));
        }
        let code = self.process.wait().await.ok().and_then(|s| s.code());
        let stderr = self.stderr.clone().await;
        let stderr = own(&stderr);
        match code {
            Some(0) => Ok(None),
            Some(255) if self.ssh => Err(Error::Ssh(SshProblem::from_stderr(stderr))),
            code => Err(Error::Failed {
                what: self.what.clone(),
                code: code.unwrap_or(254),
                message: stderr.to_string(),
            }),
        }
    }
}

/// A connection to the user's systemd. Lasts as long as this does.
#[derive(Debug)]
pub struct Bus {
    pub(crate) connection: zbus::Connection,
    link: Option<BusLink>,
}

impl Bus {
    /// Waits until the connection is lost, and says why.
    pub async fn lost(&self) -> Error {
        self.connection.closed().await;
        match &self.link {
            // Without a word from ssh, that is still what was lost.
            Some(link) => link
                .why()
                .await
                .unwrap_or_else(|| Error::Ssh(SshProblem::from_stderr(""))),
            None => Error::Bus(zbus::Error::Failure(
                "the connection was closed".to_string(),
            )),
        }
    }
}

/// The `ssh` that carries a D-Bus connection.
#[derive(Debug)]
struct BusLink {
    /// Killed when dropped.
    _process: Child,
    stderr: Said,
}

impl BusLink {
    fn open(ssh: &Ssh) -> Result<(tokio::net::UnixStream, Self)> {
        let spawn = |source| Error::Spawn {
            program: "ssh",
            source,
        };
        // Started here rather than by zbus, which would lose ssh's messages.
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().map_err(spawn)?;
        ours.set_nonblocking(true).map_err(spawn)?;
        let ours = tokio::net::UnixStream::from_std(ours).map_err(spawn)?;
        let output = theirs.try_clone().map_err(spawn)?;
        // The path is spelled out because `--user` alone connects to the
        // *system* bus up to systemd 257.
        let remote = "exec systemd-stdio-bridge -p \
                      \"unix:path=$XDG_RUNTIME_DIR/bus\"";
        let mut process = ssh
            .command(remote)
            .stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
            .stdout(Stdio::from(std::os::fd::OwnedFd::from(output)))
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(spawn)?;
        let Some(stderr) = process.stderr.take() else {
            return Err(spawn(std::io::Error::other("no pipes")));
        };
        let link = Self {
            _process: process,
            stderr: read_all(stderr),
        };
        Ok((ours, link))
    }

    /// What ssh said when it ended. `None` if it's still running, or said
    /// nothing.
    async fn why(&self) -> Option<Error> {
        let wait = Duration::from_secs(2);
        let text = tokio::time::timeout(wait, self.stderr.clone()).await.ok()?;
        if text.contains("systemd-stdio-bridge") && text.contains("not found") {
            return Some(Error::Missing("systemd-stdio-bridge".to_string()));
        }
        (!text.trim().is_empty()).then(|| Error::Ssh(SshProblem::from_stderr(&text)))
    }
}
