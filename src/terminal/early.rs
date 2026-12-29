use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{
    ChildEvent, EventedPty, EventedReadWrite, PTY_CHILD_EVENT_TOKEN, Pty,
};
use polling::os::iocp::{CompletionPacket, PollerIocpExt};
use polling::{Event, PollMode, Poller};
use std::io;
use std::sync::Arc;

pub struct Early(pub Pty);

impl EventedReadWrite for Early {
    type Reader = <Pty as EventedReadWrite>::Reader;
    type Writer = <Pty as EventedReadWrite>::Writer;

    unsafe fn register(
        &mut self,
        poller: &Arc<Poller>,
        interest: Event,
        mode: PollMode,
    ) -> io::Result<()> {
        unsafe { self.0.register(poller, interest, mode) }?;
        poller.post(CompletionPacket::new(Event::readable(
            PTY_CHILD_EVENT_TOKEN,
        )))
    }

    fn reregister(
        &mut self,
        poller: &Arc<Poller>,
        interest: Event,
        mode: PollMode,
    ) -> io::Result<()> {
        self.0.reregister(poller, interest, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.0.deregister(poller)
    }

    fn reader(&mut self) -> &mut Self::Reader {
        self.0.reader()
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.0.writer()
    }
}

impl EventedPty for Early {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.0.next_child_event()
    }
}

impl OnResize for Early {
    fn on_resize(&mut self, size: WindowSize) {
        self.0.on_resize(size);
    }
}
