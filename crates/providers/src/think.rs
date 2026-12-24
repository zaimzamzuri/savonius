//! Some open models write their thinking into the answer, between <think> and </think>. It does not belong in the answer.

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

#[derive(Default)]
pub struct ThinkFilter {
    state: State,
    held: String,
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Start,
    Inside,
    /// Between the closing mark and the first word of the answer.
    After,
    Answer,
}

pub struct Split {
    pub answer: String,
    pub thought: String,
}

impl ThinkFilter {
    pub fn feed(&mut self, text: &str) -> Split {
        let mut out = Split { answer: String::new(), thought: String::new() };
        if self.state == State::After && !text.trim_start().is_empty() {
            self.state = State::Answer;
            out.answer.push_str(text.trim_start());
            return out;
        }
        if matches!(self.state, State::After | State::Answer) {
            if self.state == State::Answer {
                out.answer.push_str(text);
            }
            return out;
        }
        self.held.push_str(text);
        if self.state == State::Start {
            let start = self.held.trim_start();
            if start.len() < OPEN.len() && OPEN.starts_with(start) {
                return out;
            }
            match start.strip_prefix(OPEN) {
                Some(rest) => {
                    self.held = rest.to_string();
                    self.state = State::Inside;
                }
                None => {
                    out.answer = std::mem::take(&mut self.held);
                    self.state = State::Answer;
                    return out;
                }
            }
        }
        if let Some(end) = self.held.find(CLOSE) {
            out.thought = self.held[..end].to_string();
            out.answer = self.held[end + CLOSE.len()..].trim_start().to_string();
            self.held.clear();
            self.state = if out.answer.is_empty() { State::After } else { State::Answer };
        } else {
            // The closing mark may arrive in pieces, so its possible beginning is held back.
            let keep = (1..CLOSE.len()).rev().find(|n| self.held.ends_with(&CLOSE[..*n])).unwrap_or(0);
            let cut = self.held.len() - keep;
            out.thought = self.held[..cut].to_string();
            self.held.drain(..cut);
        }
        out
    }

    pub fn finish(&mut self) -> Split {
        let held = std::mem::take(&mut self.held);
        match self.state {
            State::Inside => Split { answer: String::new(), thought: held },
            _ => Split { answer: held, thought: String::new() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, size: usize) -> (String, String) {
        let mut filter = ThinkFilter::default();
        let (mut answer, mut thought) = (String::new(), String::new());
        let chars: Vec<char> = text.chars().collect();
        for piece in chars.chunks(size) {
            let split = filter.feed(&piece.iter().collect::<String>());
            answer += &split.answer;
            thought += &split.thought;
        }
        let split = filter.finish();
        (answer + &split.answer, thought + &split.thought)
    }

    #[test]
    fn takes_thinking_out_whatever_the_pieces() {
        for size in 1..12 {
            assert_eq!(
                run("<think>\nhm < </thin é\n</think>\n\nHello", size),
                ("Hello".into(), "\nhm < </thin é\n".into()),
                "{size}"
            );
            assert_eq!(run("Use <think> tags", size), ("Use <think> tags".into(), "".into()), "{size}");
            assert_eq!(run("<think>never closed", size), ("".into(), "never closed".into()), "{size}");
            assert_eq!(run("<th", size), ("<th".into(), "".into()), "{size}");
            assert_eq!(run("  \n <b>", size), ("  \n <b>".into(), "".into()), "{size}");
        }
    }
}
