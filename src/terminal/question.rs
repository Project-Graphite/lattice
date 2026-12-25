use super::Terminal;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};
use regex::Regex;
use std::sync::LazyLock;

const LINES_READ: i32 = 60;
const LONGEST: usize = 24;
const MOST_BELOW: usize = 6;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub words: String,
    pub more: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub text: String,
    pub choices: Vec<Choice>,
    pub marked: usize,
}

fn is_ruled(line: &str) -> bool {
    line.contains(['─', '━', '▔'])
}

fn question(lines: &[String]) -> Option<Question> {
    static CHOICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*([❯›>]\s*)?([1-9])\.\s+(\S.*)$").expect("a valid pattern")
    });
    let is_first = |line: &String| CHOICE.captures(line).is_some_and(|found| &found[2] == "1");
    let first = lines.iter().rposition(is_first)?;
    let mut marked = None;
    let mut choices = Vec::<Choice>::new();
    let (mut is_open, mut below) = (true, 0);
    for line in &lines[first..] {
        let line = line.trim_end();
        let found = CHOICE.captures(line);
        let next = (choices.len() + 1).to_string();
        if let Some(found) = found.filter(|found| found[2] == next) {
            marked = marked.or(found.get(1).map(|_| choices.len()));
            let (words, hint) = found[3].split_once("   ").unwrap_or((&found[3], ""));
            choices.push(Choice {
                words: words.to_owned(),
                more: hint.trim().to_owned(),
            });
            (is_open, below) = (true, 0);
        } else if line.is_empty() || is_ruled(line) {
            is_open = false;
        } else if let Some(choice) = choices.last_mut().filter(|_| is_open) {
            choice.more = format!("{} {}", choice.more, line.trim()).trim().to_owned();
        } else {
            below += 1;
        }
    }
    let is_answered = choices.len() < 2 || below > MOST_BELOW;
    if is_answered || choices.iter().any(|choice| choice.words.starts_with('[')) {
        return None;
    }
    let above = &lines[first.saturating_sub(LONGEST)..first];
    let ends = above.iter().rposition(|line| !line.trim().is_empty());
    let above = &above[..ends.map_or(0, |at| at + 1)];
    let ruled = above.iter().rposition(|line| is_ruled(line));
    let is_gap = |rows: &[String]| rows.iter().all(|line| line.trim().is_empty());
    let apart = || above.windows(2).rposition(is_gap).map(|at| at + 1);
    let above = above[ruled.or_else(apart).map_or(0, |at| at + 1)..].iter();
    let above = above.filter(|line| line.is_empty() || !line.trim().trim_matches('╌').is_empty());
    let spoken = above.clone().filter(|line| !line.trim().is_empty());
    let shared = spoken
        .map(|line| line.len() - line.trim_start().len())
        .min();
    let text = above
        .map(|line| {
            line.get(shared.unwrap_or_default()..)
                .unwrap_or_default()
                .trim_end()
        })
        .collect::<Vec<_>>()
        .join("\n");
    Some(Question {
        text: text.trim_matches('\n').to_owned(),
        choices,
        marked: marked?,
    })
}

impl Terminal {
    pub fn question(&self) -> Option<Question> {
        let term = self.term.lock();
        let last = term.bottommost_line();
        let first = term.topmost_line().max(last - LINES_READ);
        let lines = (first.0..=last.0).map(|line| {
            let (from, to) = (
                Point::new(line.into(), Column(0)),
                Point::new(line.into(), term.last_column()),
            );
            term.bounds_to_string(from, to)
                .trim_end_matches('\n')
                .to_owned()
        });
        let lines = lines.collect::<Vec<_>>();
        question(&lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(screen: &str) -> Option<Question> {
        question(&screen.lines().map(str::to_owned).collect::<Vec<_>>())
    }

    fn choice(words: &str, more: &str) -> Choice {
        Choice {
            words: words.to_owned(),
            more: more.to_owned(),
        }
    }

    #[test]
    fn a_question_is_read_with_its_choices() {
        let screen = "
  Walk around it once.

▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Switch model?
  Your next response will be slower and use more tokens

  ❯ 1. Yes, switch to Fable 5.2
    2. No, go back

  enter to confirm · esc to cancel";
        assert_eq!(
            asked(screen),
            Some(Question {
                text: "Switch model?\nYour next response will be slower and use more tokens"
                    .to_owned(),
                choices: vec![
                    choice("Yes, switch to Fable 5.2", ""),
                    choice("No, go back", "")
                ],
                marked: 0,
            })
        );
    }

    #[test]
    fn a_choice_keeps_what_is_said_about_it() {
        let screen = "
──────────────────────
  Ask · Paint

  Which paint?
    1. Green
       Like the grass
  ❯ 2. Red
       Like the barn
    3. Tell Claude what to change          shift+tab to approve

  ↑/↓ to navigate · enter to select · esc to cancel";
        let question = asked(screen).unwrap();
        assert_eq!(question.text, "Ask · Paint\n\nWhich paint?");
        assert_eq!(
            question.choices,
            [
                choice("Green", "Like the grass"),
                choice("Red", "Like the barn"),
                choice("Tell Claude what to change", "shift+tab to approve"),
            ]
        );
        assert_eq!(question.marked, 1);
    }

    #[test]
    fn without_a_line_above_it_the_question_starts_after_the_last_gap() {
        let screen = "
• Let me look at the gate first.

    ▸ Running echo hinge


  Would you like to run the following command?

  $ echo hinge


› 1. Yes, proceed (y)
  2. No, and tell Codex what to do differently (esc)";
        let question = asked(screen).unwrap();
        assert_eq!(
            question.text,
            "Would you like to run the following command?\n\n$ echo hinge"
        );
    }

    #[test]
    fn a_plan_above_the_question_is_not_taken_for_choices() {
        let screen = "
 Bash command

 ╌╌╌╌╌╌╌╌╌╌╌╌╌╌
  1. Oil both hinges
  2. Paint the gate
 ╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Do you want to proceed?
 › 1. Yes
   2. No";
        let question = asked(screen).unwrap();
        assert_eq!(question.choices, [choice("Yes", ""), choice("No", "")]);
        assert!(question.text.starts_with("Bash command\n\n 1. Oil"));
        assert!(!question.text.contains('╌'));
    }

    #[test]
    fn what_cannot_be_answered_with_one_key_is_left_to_the_terminal() {
        let list = "  Steps\n    1. Oil the hinge\n    2. Paint the gate";
        assert_eq!(asked(list), None);
        let several = "  Which?\n  ❯ 1. [ ] Green\n    2. [✔] Red";
        assert_eq!(asked(several), None);
        assert_eq!(asked("❯ 1. Only this"), None);
        let said = "❯ 1. Oil the hinge\n  2. Paint the gate\n";
        assert!(asked(said).is_some());
        assert_eq!(asked(&format!("{said}{}", "\n● Done\n".repeat(7))), None);
        assert_eq!(asked(""), None);
    }
}
