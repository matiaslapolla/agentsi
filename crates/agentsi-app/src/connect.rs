//! How the window reaches its core. The window opens before the core answers, so nothing here runs
//! on the thread of the window, except the short wait of [`Line::open`].

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use agentsi_proto::client::{connect_or_start, find_core_bin};
use agentsi_proto::socket::{SocketPath, socket_path};
use futures::channel::{mpsc, oneshot};
use futures::executor::block_on;
use futures::future::{Either, select};

use crate::link::{Link, LinkEvent};

/// How long the window waits for a core at its start. One that runs answers in a few
/// milliseconds, and then the first frame has its data. One that starts takes longer.
const FIRST_WAIT: Duration = Duration::from_millis(150);

/// The pauses before the tries after a lost core. A core that a service or an update starts again
/// comes in this time, so the window does not start another one beside it.
pub const PAUSES: [Duration; 4] = [
    Duration::from_millis(200),
    Duration::from_millis(800),
    Duration::from_secs(2),
    Duration::from_secs(3),
];
/// The pause between the tries after that. They only look for a core. "Try again" starts one.
pub const LONG_PAUSE: Duration = Duration::from_secs(10);

pub type Connection = (Arc<Link>, mpsc::UnboundedReceiver<LinkEvent>);
pub type Dialed = Result<Connection, String>;

/// Where the core is, and the program that starts one.
pub struct Dial {
    socket: Result<SocketPath, String>,
    bin: Option<PathBuf>,
}

impl Dial {
    pub fn detect() -> Dial {
        Dial {
            socket: socket_path().map_err(|e| e.to_string()),
            bin: find_core_bin(),
        }
    }

    #[cfg(test)]
    pub fn to(socket: &std::path::Path, bin: Option<PathBuf>) -> Dial {
        Dial {
            socket: Ok(SocketPath {
                path: socket.into(),
                default: false,
            }),
            bin,
        }
    }

    /// Connects, and with `start` starts a core when none listens. It blocks.
    fn run(&self, start: bool) -> Dialed {
        let socket = self.socket.as_ref().map_err(String::clone)?;
        let stream = match UnixStream::connect(&socket.path) {
            Err(_) if start => {
                let bin = self
                    .bin
                    .as_ref()
                    .ok_or("The program agentsi-core is missing. Install AgentSI again.")?;
                connect_or_start(socket, bin)
            }
            other => other,
        };
        let stream = stream.map_err(|e| format!("The core does not run: {e}"))?;
        Link::start(stream, "agentsi-app").map_err(|e| format!("The core does not answer: {e}"))
    }

    /// [`Dial::run`] on its own thread.
    pub fn dial(self: &Arc<Self>, start: bool) -> oneshot::Receiver<Dialed> {
        let (tell, answer) = oneshot::channel();
        let me = self.clone();
        std::thread::spawn(move || {
            let _ = tell.send(me.run(start));
        });
        answer
    }
}

/// The connection of a window at its start.
pub struct Line {
    /// `None`: a test, which connects one time.
    pub dial: Option<Arc<Dial>>,
    pub first: First,
}

pub enum First {
    Up(mpsc::UnboundedReceiver<LinkEvent>),
    /// The core has not answered yet.
    Wait(oneshot::Receiver<Dialed>),
    Failed(String),
}

impl Line {
    /// Connects, or starts a core. When that takes long, the link has no core for now. `wait`
    /// waits to the end: a bench needs the core.
    pub fn open(wait: bool) -> (Arc<Link>, Line) {
        let dial = Arc::new(Dial::detect());
        let answer = dial.dial(true);
        let answer = if wait {
            Either::Left(block_on(answer))
        } else {
            let (tell, late) = oneshot::channel::<()>();
            std::thread::spawn(move || {
                std::thread::sleep(FIRST_WAIT);
                let _ = tell.send(());
            });
            match block_on(select(answer, late)) {
                Either::Left((answer, _)) => Either::Left(answer),
                Either::Right((_, answer)) => Either::Right(answer),
            }
        };
        let gone = || Err("The connection to the core stopped.".to_string());
        let (link, first) = match answer {
            Either::Left(answer) => match answer.unwrap_or_else(|_| gone()) {
                Ok((link, events)) => (link, First::Up(events)),
                Err(why) => (Arc::new(Link::off(&why)), First::Failed(why)),
            },
            Either::Right(answer) => (
                Arc::new(Link::off("the core has not answered yet")),
                First::Wait(answer),
            ),
        };
        let dial = Some(dial);
        (link, Line { dial, first })
    }

    #[cfg(test)]
    pub fn of(events: mpsc::UnboundedReceiver<LinkEvent>) -> Line {
        Line {
            dial: None,
            first: First::Up(events),
        }
    }
}
