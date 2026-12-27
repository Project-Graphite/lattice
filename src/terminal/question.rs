use super::{Terminal, text_of};
use crate::agents::Agent;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Line;
use alacritty_terminal::term::TermMode;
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

impl Question {
    pub fn is_about(&self, command: &str) -> bool {
        let bare = |text: &str| text.split_whitespace().collect::<String>();
        let blocks = self.text.split("\n\n").map(bare).collect::<Vec<_>>();
        let command = bare(command);
        (0..blocks.len())
            .any(|from| (from..blocks.len()).any(|to| blocks[from..=to].concat() == command))
    }
}

const RULES: [char; 3] = ['─', '━', '▔'];

fn question(lines: &[String], has_gaps: bool, is_whole: bool) -> Option<Question> {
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
        } else if line.is_empty() || line.contains(RULES) {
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
    Some(Question {
        text: text_above(&lines[..first], has_gaps, is_whole)?,
        choices,
        marked: marked?,
    })
}

fn pointed(lines: &[String]) -> Option<Question> {
    let is_empty = |line: &String| line.trim().is_empty();
    let says = lines.iter().rposition(|line| !is_empty(line))?;
    if !lines[says].to_lowercase().contains("enter to ") {
        return None;
    }
    let last = lines[..says].iter().rposition(|line| !is_empty(line))?;
    let first = lines[..last].iter().rposition(is_empty)? + 1;
    let rows = &lines[first..=last];
    let pointed = |line: &String| Some(line.trim_start().strip_prefix('❯')?.trim().to_owned());
    let marked = rows.iter().position(|line| pointed(line).is_some())?;
    let column = |line: &str| {
        line.chars()
            .take_while(|letter| " ❯".contains(*letter))
            .count()
    };
    let is_level = |line: &String| column(line) == column(&rows[marked]);
    let words = |line: &String| pointed(line).unwrap_or_else(|| line.trim().to_owned());
    let is_other = |words: &String| {
        words.starts_with(|letter: char| letter.is_ascii_digit() || "[◯◉☐☒".contains(letter))
    };
    let choices = rows.iter().map(words).collect::<Vec<_>>();
    if choices.len() < 2 || !rows.iter().all(is_level) || choices.iter().any(is_other) {
        return None;
    }
    let choices = choices.into_iter().map(|words| Choice {
        words,
        more: String::new(),
    });
    Some(Question {
        text: text_above(&lines[..first], false, false)?,
        choices: choices.collect(),
        marked,
    })
}

fn text_above(above: &[String], has_gaps: bool, is_whole: bool) -> Option<String> {
    let first = above.len();
    let ends = above.iter().rposition(|line| !line.trim().is_empty());
    let above = &above[..ends.map_or(0, |at| at + 1)];
    let is_rule =
        |line: &String| line.starts_with(RULES) && line.trim_end().trim_matches(RULES).is_empty();
    let is_gap = |rows: &[String]| rows.iter().all(|line| line.trim().is_empty());
    let asks = |rows: &[String]| {
        is_gap(&rows[..2]) && rows[2].starts_with(' ') && rows[2].trim_end().ends_with('?')
    };
    let title = above.windows(3).position(asks).filter(|_| has_gaps);
    let start = title
        .map(|at| at + 2)
        .or_else(|| Some(above.iter().rposition(is_rule)? + 1))
        .or_else(|| (is_whole && !above.windows(2).any(is_gap)).then_some(0))
        .filter(|start| first - start <= LONGEST)?;
    let above = above[start..].iter();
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
    Some(text.trim_matches('\n').to_owned())
}

fn without_inset(line: String) -> String {
    if line.trim().trim_matches(RULES).is_empty() {
        return line.trim().to_owned();
    }
    line
}

impl Terminal {
    fn lines_read(&self) -> (Vec<String>, bool) {
        let term = self.term.lock();
        let (top, last) = (term.topmost_line(), term.bottommost_line());
        let first = top.max(last - LINES_READ);
        let is_whole = first == top && !term.mode().contains(TermMode::ALT_SCREEN);
        let lines = (first.0..=last.0).map(|line| {
            text_of(&term, Line(line), Line(line))
                .trim_end_matches('\n')
                .to_owned()
        });
        (lines.collect(), is_whole)
    }

    pub fn question(&self, agent: Agent, is_plan_known: bool) -> Option<Question> {
        let (mut lines, is_whole) = self.lines_read();
        if is_plan_known {
            lines = lines.into_iter().map(without_inset).collect();
        }
        pointed(&lines).or_else(|| question(&lines, agent == Agent::Codex, is_whole))
    }

    pub fn is_pointed_at(&self) -> bool {
        pointed(&self.lines_read().0).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(screen: &str) -> Option<Question> {
        let lines = screen.lines().map(str::to_owned).collect::<Vec<_>>();
        question(&lines, true, true)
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
    fn a_question_is_about_the_command_it_shows_whole() {
        let screen = "
──────────────────────
  Bash command
  Oil the hinge

╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
  cat hinge &&

  git push
  --force
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

  Do you want to proceed?
  ❯ 1. Yes
    2. No";
        let question = asked(screen).unwrap();
        assert!(question.is_about("cat hinge &&\n\ngit push --force"));
        for other in ["git push", "cat hinge", "hinge && git push --force"] {
            assert!(!question.is_about(other), "{other}");
        }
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
    fn a_question_without_numbers_is_read_with_the_choice_it_points_at() {
        let screen = "
──────────────────────
 Trust this folder?

 C:\\orchard

 Files here can run code without asking.

 ❯ No, exit
   Yes, I trust this folder

 enter to confirm · esc to cancel

";
        let read = |screen: &str| {
            let lines = screen.lines().map(str::to_owned).collect::<Vec<_>>();
            pointed(&lines)
        };
        let question = read(screen).unwrap();
        assert_eq!(
            question.text,
            "Trust this folder?\n\nC:\\orchard\n\nFiles here can run code without asking."
        );
        assert_eq!(
            question.choices,
            [
                choice("No, exit", ""),
                choice("Yes, I trust this folder", "")
            ]
        );
        assert_eq!(question.marked, 0);
        let left = [
            screen.to_owned() + "Claude Code didn't start.",
            screen.replace("❯ No", "  No"),
            screen.replace("❯ No", "❯ [✔] No"),
            screen.replace("❯ No", "❯ 1. No"),
            screen.replace("   Yes", "     Yes"),
        ];
        for screen in left {
            assert_eq!(read(&screen), None, "{screen}");
        }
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
    fn the_question_below_a_known_plan_starts_at_the_line_above_it() {
        let rule = "─".repeat(30);
        let screen = format!(
            "{rule}
  Ready to code?
  Here is Claude's plan:
 ╌╌╌╌╌╌╌╌╌╌╌╌╌╌
  1. Oil both hinges
  2. Paint the gate
 ╌╌╌╌╌╌╌╌╌╌╌╌╌╌
{}
  {rule}
   Would you like to proceed?

   ❯ 1. Yes, and use auto mode
     2. Tell Claude what to change
        shift+tab to approve with this feedback

   ctrl+g to edit in Notepad",
            "\n".repeat(LONGEST)
        );
        assert_eq!(asked(&screen), None);
        let lines = screen.lines().map(str::to_owned).map(without_inset);
        let question = question(&lines.collect::<Vec<_>>(), false, false).unwrap();
        assert_eq!(question.text, "Would you like to proceed?");
        assert_eq!(
            question.choices,
            [
                choice("Yes, and use auto mode", ""),
                choice(
                    "Tell Claude what to change",
                    "shift+tab to approve with this feedback"
                ),
            ]
        );
    }

    #[test]
    fn a_question_that_may_not_be_whole_is_left_to_the_terminal() {
        let rule = "─".repeat(30);
        let ends = " Do you want to proceed?\n ❯ 1. Yes\n   2. No";
        let asks = |said: &str| format!("{rule}\n Bash command\n\n{said}\n\n{ends}");
        let read = |screen: &str, has_gaps: bool, is_whole: bool| {
            let lines = screen.lines().map(str::to_owned).collect::<Vec<_>>();
            question(&lines, has_gaps, is_whole).map(|question| question.text)
        };
        let ruled = asks(&format!("   echo plum\n   {rule}\n\n\n   echo pear"));
        let text = read(&ruled, true, true).unwrap();
        assert!(text.starts_with("Bash command\n\n  echo plum\n"));
        assert_eq!(
            read(&asks(&["   echo plum"; 30].join("\n")), true, true),
            None
        );
        let cut = format!("   echo plum\n   echo pear\n\n{ends}");
        assert!(read(&cut, true, true).is_some());
        assert_eq!(read(&cut, true, false), None);
        let apart = format!("   echo plum\n\n\n   echo pear\n\n{ends}");
        assert_eq!(read(&apart, true, true), None);
        assert!(read(&format!("   echo plum\n\n\n{ends}"), true, true).is_some());
        let twice = format!("\n\n Run this?\n\n   echo plum\n\n\n{ends}");
        let text = read(&twice, true, false).unwrap();
        assert!(text.starts_with("Run this?\n\n  echo plum\n"));
        assert_eq!(
            read(&format!("   echo plum\n\n\n{ends}"), false, true),
            None
        );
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
