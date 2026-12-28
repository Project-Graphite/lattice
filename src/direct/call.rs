use serde_json::Value;

const STARTS: [&str; 3] = [
    "Started a call",
    "Already on a call",
    "[TALK FROM A VOICE CALL",
];
const ENDS: [&str; 3] = [
    "Ended the call",
    "Not on a call",
    "The call was ended before it started",
];
const BREAKS: [&str; 10] = [
    "Call ended",
    "Claude's safeguards ended the call",
    "Couldn't start the call",
    "Couldn't connect the call",
    "Couldn't open the microphone",
    "Couldn't reach the voice service",
    "No microphone found",
    "No speaker found",
    "Claude Code can't use a microphone",
    "The voice service is busy",
];
const IN_LATTICE: [(&str, &str); 6] = [
    ("Call ended. ", ""),
    ("Run /voice call to retry", "Call again"),
    ("Run /voice call to start a new one", "Call again"),
    ("Run /voice call again", "Call again"),
    ("run /voice call", "call again"),
    ("then /voice call", "then call again"),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Called {
    Calling,
    On,
    Muted(bool),
    ShowsMuted(bool),
    Over(Option<String>),
}

pub fn heard(said: &Value) -> Option<Called> {
    if let Some(is_muted) = said["muted"].as_bool() {
        return Some(Called::ShowsMuted(is_muted));
    }
    let asks = said["asked"] == "call";
    let Some(words) = said["said"].as_str() else {
        return asks.then_some(Called::Calling);
    };
    let words = words.trim().replace('’', "'");
    let is = |known: &[&str]| known.iter().any(|start| words.starts_with(start));
    match () {
        () if is(&STARTS) => Some(Called::On),
        () if is(&["A call is already starting"]) => Some(Called::Calling),
        () if is(&["Muted the microphone"]) => Some(Called::Muted(true)),
        () if is(&["Unmuted the microphone"]) => Some(Called::Muted(false)),
        () if is(&ENDS) || words == "Call ended." => Some(Called::Over(None)),
        () if is(&BREAKS) || asks && !words.is_empty() => {
            let why = IN_LATTICE
                .iter()
                .fold(words, |why, (theirs, ours)| why.replace(theirs, ours));
            Some(Called::Over(Some(why)))
        }
        () => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_call_is_known_by_what_claude_code_says_about_it() {
        let over = |why: &str| Some(Called::Over(Some(why.to_owned())));
        let said = |words: &str| heard(&json!({"k": "call", "said": words}));
        let answers = |words: &str| heard(&json!({"k": "call", "asked": "call", "said": words}));
        assert_eq!(heard(&json!({"asked": "call"})), Some(Called::Calling));
        assert_eq!(heard(&json!({"asked": "hangup"})), None);
        assert_eq!(
            heard(&json!({"asked": "tap", "said": "Voice mode on"})),
            None
        );
        assert_eq!(
            heard(&json!({"muted": true})),
            Some(Called::ShowsMuted(true))
        );
        for (words, called) in [
            ("Started a call with Claude.", Called::On),
            ("Muted the microphone.", Called::Muted(true)),
            ("Unmuted the microphone.", Called::Muted(false)),
            ("Ended the call.", Called::Over(None)),
            ("Call ended.", Called::Over(None)),
        ] {
            assert_eq!(said(words), Some(called));
        }
        assert_eq!(answers(""), None);
        assert_eq!(
            answers("Voice calls aren’t available for this account."),
            over("Voice calls aren't available for this account.")
        );
        assert_eq!(
            said("Call ended. The audio connection was lost. Run /voice call to retry."),
            over("The audio connection was lost. Call again.")
        );
        assert_eq!(
            said("No microphone found. Connect one, then run /voice call."),
            over("No microphone found. Connect one, then call again.")
        );
        for tip in [
            "Talk with Claude out loud · /voice call",
            "To talk with Claude out loud instead, run /voice call.",
            "The speaker in the hall is too loud",
        ] {
            assert_eq!(said(tip), None);
        }
    }
}
