use std::collections::VecDeque;
use std::future::poll_fn;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};

struct State<T> {
    queue: VecDeque<T>,
    waker: Option<Waker>,
}

pub struct Mailbox<T>(Arc<Mutex<State<T>>>);

pub fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<T> Clone for Mailbox<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Mailbox<T> {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            queue: VecDeque::new(),
            waker: None,
        })))
    }

    pub fn send(&self, item: T) {
        self.push(item, |_| {});
    }

    pub fn replace(&self, item: T) {
        self.push(item, VecDeque::clear);
    }

    fn push(&self, item: T, before: impl FnOnce(&mut VecDeque<T>)) {
        let mut state = locked(&self.0);
        before(&mut state.queue);
        state.queue.push_back(item);
        let waker = state.waker.take();
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub fn empty(&self) -> VecDeque<T> {
        std::mem::take(&mut locked(&self.0).queue)
    }

    pub async fn receive(&self) -> VecDeque<T> {
        poll_fn(|cx| {
            let mut state = locked(&self.0);
            if state.queue.is_empty() {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(std::mem::take(&mut state.queue))
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::task::Context;

    #[test]
    fn a_receiver_gets_everything_sent_since_it_last_looked() {
        let mailbox = Mailbox::new();
        let mut cx = Context::from_waker(Waker::noop());
        assert!(pin!(mailbox.receive()).poll(&mut cx).is_pending());
        mailbox.send(1);
        mailbox.send(2);
        assert_eq!(
            pin!(mailbox.receive()).poll(&mut cx),
            Poll::Ready(VecDeque::from([1, 2]))
        );
    }

    #[test]
    fn replacing_keeps_only_the_latest_item() {
        let mailbox = Mailbox::new();
        mailbox.replace(1);
        mailbox.replace(2);
        assert_eq!(
            pin!(mailbox.receive()).poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(VecDeque::from([2]))
        );
    }
}
