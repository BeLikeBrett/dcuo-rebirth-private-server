//! The news and the list of what works, as they are on the project's page right now. So both are never as old as the
//! launcher. What came last is kept for when there is no connection, and what the launcher came with is always there.
use crate::update;
use eframe::egui::Context;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

const FROM: &str = "https://raw.githubusercontent.com/BeLikeBrett/dcuo-rebirth-private-server/main/docs";
const NAMES: [&str; 2] = ["NEWS.md", "CHECKLIST.md"];
const PACKED: [&str; 2] = [include_str!("../../docs/NEWS.md"), include_str!("../../docs/CHECKLIST.md")];
/// GitHub itself takes up to five minutes to hand out a change.
const EVERY: Duration = Duration::from_secs(150);
const LARGEST: u64 = 1 << 20;

/// `<!-- 2026-12-25 07:40 -->`, the first line of both lists. The later one wins. Without one it is older than any other.
fn written(text: &str) -> &str {
    text.lines().next().and_then(|l| l.trim().strip_prefix("<!--")?.strip_suffix("-->")).map_or("", str::trim)
}

/// What came back for each list: nothing if it is still the same, or the text and the mark it can be asked for by.
type Answer = [io::Result<Option<(String, String)>>; 2];

pub struct Live {
    texts: [String; 2],
    marks: [String; 2],
    asked: Option<Instant>,
    /// GitHub answered the last time, for both.
    pub reached: bool,
    /// Read the lists from this folder instead, to see them before they are on GitHub.
    own: Option<PathBuf>,
    answers: (Sender<Answer>, Receiver<Answer>),
}

fn kept(name: &str) -> Option<PathBuf> {
    Some(crate::settings::folder()?.join("lists").join(name))
}

impl Live {
    pub fn new() -> Self {
        let last = |n: usize| {
            let kept = kept(NAMES[n]).and_then(|p| fs::read_to_string(p).ok()).filter(|t| written(t) >= written(PACKED[n]));
            kept.unwrap_or_else(|| PACKED[n].to_owned())
        };
        Self { texts: [last(0), last(1)], marks: Default::default(), asked: None, reached: false, own: env::var_os("DCUO_LISTS").map(PathBuf::from), answers: channel() }
    }

    pub fn news(&self) -> &str {
        &self.texts[0]
    }

    pub fn checklist(&self) -> &str {
        &self.texts[1]
    }

    /// True when one of the lists is another one than before.
    pub fn step(&mut self, ctx: &Context) -> bool {
        if let Some(folder) = &self.own {
            if self.asked.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                return false;
            }
            self.asked = Some(Instant::now());
            ctx.request_repaint_after(Duration::from_secs(2));
            let now = NAMES.map(|name| fs::read_to_string(folder.join(name)));
            self.reached = now.iter().all(Result::is_ok);
            let mut new = false;
            for (text, now) in self.texts.iter_mut().zip(now.into_iter().map(Result::unwrap_or_default)) {
                if !now.is_empty() && *text != now {
                    (*text, new) = (now, true);
                }
            }
            return new;
        }
        if self.asked.is_none_or(|t| t.elapsed() > EVERY) {
            self.asked = Some(Instant::now());
            let (send, ctx, marks) = (self.answers.0.clone(), ctx.clone(), self.marks.clone());
            thread::spawn(move || {
                let _ = send.send(ask(&marks));
                ctx.request_repaint();
            });
        }
        let mut new = false;
        while let Ok(answer) = self.answers.1.try_recv() {
            self.reached = answer.iter().all(Result::is_ok);
            for (n, list) in answer.into_iter().enumerate() {
                if let Ok(Some((text, mark))) = list {
                    self.marks[n] = mark;
                    new |= self.take(n, text);
                }
            }
        }
        new
    }

    fn take(&mut self, n: usize, text: String) -> bool {
        if text == self.texts[n] || written(&text) < written(&self.texts[n]) {
            return false;
        }
        if let Some(path) = kept(NAMES[n]) {
            // Only for the next time without a connection, so nothing is lost if it can't be written.
            let _ = path.parent().map(fs::create_dir_all);
            let _ = fs::write(path, &text);
        }
        self.texts[n] = text;
        true
    }
}

fn ask(marks: &[String; 2]) -> Answer {
    let agent = update::agent();
    let get = |n: usize| -> io::Result<Option<(String, String)>> {
        let mut answer = agent.get(format!("{FROM}/{}", NAMES[n])).header("If-None-Match", &marks[n]).call().map_err(io::Error::other)?;
        if answer.status() == 304 {
            return Ok(None);
        }
        let mark = answer.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        let text = answer.body_mut().with_config().limit(LARGEST).read_to_string().map_err(io::Error::other)?;
        Ok(Some((text, mark)))
    };
    [get(0), get(1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_later_list_wins() {
        assert_eq!(written("<!-- 2026-12-25 07:40 -->\n# News"), "2026-12-25 07:40");
        assert!(written("# News").is_empty());
        for text in PACKED {
            assert_eq!(written(text).len(), "2026-12-25 07:40".len(), "the lists need a date in their first line");
        }
        let at = |minute: u8, more: &str| format!("<!-- 2026-12-25 07:{minute} -->\n{more}");
        let mut live = Live { texts: [at(40, "a"), at(40, "b")], marks: Default::default(), asked: None, reached: false, own: None, answers: channel() };
        assert!(!live.take(0, "# News without a date".into()) && !live.take(0, at(39, "c")) && !live.take(0, at(40, "a")));
        assert_eq!(live.news(), at(40, "a"));
    }
}
