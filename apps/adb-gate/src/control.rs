// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's end of the control channel (`actingcommand_adb_gate_link`): who may ask is the system's
//! to say, the current user alone. Each client has a thread of its own and may stay for as long as it
//! likes: that its line ends is how the Runtime learns that the gate is gone.

use crate::post::Post;
use crate::say;
use actingcommand_adb_gate_link::{Answer, Ask, Channel, Line};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long the gate that asked for the port has to say that it took it.
const TAKING: Duration = Duration::from_secs(10);
/// How long the gate waits after the system gave it no client, before it asks again.
const PAUSE: Duration = Duration::from_millis(100);

/// Answers whoever asks for as long as the process runs.
pub(crate) fn serve(post: &Arc<Post>, mut channel: Channel) {
    let mut failing = false;
    loop {
        match channel.accept() {
            Ok(line) => {
                failing = false;
                let post = Arc::clone(post);
                let started = thread::Builder::new()
                    .name("adb-gate-control".to_owned())
                    .spawn(move || converse(&post, line));
                if let Err(error) = started {
                    say(&format!("no thread for a control client: {error}"));
                }
            }
            Err(error) => {
                if !failing {
                    say(&format!("the system gave no control client: {error}"));
                }
                failing = true;
                thread::sleep(PAUSE);
            }
        }
    }
}

fn converse(post: &Post, mut line: Line) {
    let mut handed_over = false;
    // What an external step lends, with its job: held here, so that it ends with the line.
    let mut loan = None;
    loop {
        let until = handed_over.then(|| Instant::now() + TAKING);
        // A client that went away, or one that asked for the port and is silent, is done with.
        let Ok(Some(asked)) = line.line(until) else {
            break;
        };
        let answer = match serde_json::from_str::<Ask>(&asked) {
            Ok(Ask::Status) => Answer::Status(Box::new(post.status())),
            Ok(Ask::JudgeBy { rules }) => {
                if post.gate().judge_by(&rules) {
                    say(&format!(
                        "judges by mode {} from here on, {} programs on its list",
                        rules.mode,
                        rules.allow.len()
                    ));
                    Answer::Status(Box::new(post.status()))
                } else {
                    say(
                        "was told a list it cannot tell every program of; it goes by the one before",
                    );
                    Answer::NotUnderstood
                }
            }
            Ok(Ask::Counts) => Answer::Counts(Box::new(post.counts())),
            Ok(Ask::Recorded { news, lost }) => {
                let news = usize::try_from(news).unwrap_or(usize::MAX);
                post.gate().recorded(news, lost);
                Answer::Status(Box::new(post.status()))
            }
            Ok(Ask::Lend { loan: lent }) => {
                let job = lent.job;
                match post.gate().lend(lent) {
                    Ok(kept) => {
                        say(&format!(
                            "an external step runs in job {job}; its programs reach what it lends alone"
                        ));
                        loan = Some((job, kept));
                        Answer::Lent
                    }
                    Err(why) => why,
                }
            }
            Ok(Ask::HandOver) => match post.hand_over() {
                Some(stood) => {
                    handed_over = true;
                    Answer::HandedOver {
                        mode: post.gate().mode(),
                        stood,
                    }
                }
                None => Answer::Busy,
            },
            Ok(Ask::Taken) if handed_over => {
                say("another gate took the port; this one ends");
                std::process::exit(0);
            }
            Ok(Ask::Leave) => match post.leave() {
                Some(last) => {
                    say("was told to leave; this gate ends and starts no adb server any more");
                    // It ends all the same when whoever asked is gone.
                    let _ = line.say(&Answer::Leaving(Box::new(last)));
                    std::process::exit(0);
                }
                None => Answer::Busy,
            },
            Ok(Ask::Taken) | Err(_) => Answer::NotUnderstood,
        };
        if line.say(&answer).is_err() {
            break;
        }
    }
    if let Some((job, kept)) = loan {
        drop(kept);
        say(&format!("the external step in job {job} is over"));
    }
    if handed_over {
        post.take_back();
    }
}
