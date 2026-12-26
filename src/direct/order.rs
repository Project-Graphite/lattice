use super::codex::hello;
use super::rpc::{self, Out, Protocol};
use super::{Command, Event};
use crate::terminal::Launch;
use serde_json::{Value, json};
use std::vec;

pub type Order = (&'static str, Value);

struct Orders {
    waiting: vec::IntoIter<Order>,
    is_met: bool,
    problem: Option<String>,
}

impl Protocol for Orders {
    const MARKED: bool = false;

    fn begin(&mut self, out: &mut Out) {
        out.ask("initialize", hello());
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        if message["id"].is_null() {
            return;
        }
        if let Some(problem) = message["error"]["message"].as_str() {
            self.problem.get_or_insert_with(|| problem.to_owned());
        }
        if !self.is_met {
            self.is_met = true;
            out.notify("initialized", json!({}));
        }
        match self.waiting.next() {
            Some((method, params)) => {
                out.ask(method, params);
            }
            None => out.tell(Event::Gone(self.problem.take())),
        }
    }

    fn obey(&mut self, _: Command, _: &mut Out) {}
}

pub async fn carry_out(launch: Launch, orders: Vec<Order>) -> Result<(), String> {
    let orders = Orders {
        waiting: orders.into_iter(),
        is_met: false,
        problem: None,
    };
    let connection =
        rpc::connect(launch, orders).map_err(|error| format!("Codex could not start: {error}"))?;
    loop {
        for event in connection.told.receive().await {
            if let Event::Gone(problem) = event {
                return problem.map_or(Ok(()), Err);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_go_to_one_server_one_after_the_other_and_the_first_problem_is_told() {
        let mut orders = Orders {
            waiting: vec![
                ("thread/unarchive", json!({"threadId": "plum"})),
                (
                    "thread/name/set",
                    json!({"threadId": "plum", "name": "Plums"}),
                ),
            ]
            .into_iter(),
            is_met: false,
            problem: None,
        };
        let mut out = Out::default();
        orders.begin(&mut out);
        orders.hear(json!({"method": "thread/started", "params": {}}), &mut out);
        orders.hear(json!({"id": 1, "result": {}}), &mut out);
        let refused = json!({"id": 2, "error": {"message": "no rollout found"}});
        let sent = |out: &Out| {
            let sent = out.lines.iter().filter_map(|line| line["method"].as_str());
            sent.map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(
            sent(&out),
            ["initialize", "initialized", "thread/unarchive"]
        );
        orders.hear(refused, &mut out);
        assert_eq!(sent(&out)[3..], ["thread/name/set"]);
        assert_eq!(out.events, []);
        orders.hear(json!({"id": 3, "result": {}}), &mut out);
        let told = Event::Gone(Some("no rollout found".to_owned()));
        assert_eq!(out.events, [told]);
    }
}
