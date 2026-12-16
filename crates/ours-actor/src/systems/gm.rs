//! GM lines as setup: `/lv`, `/ok`, `/ci`, `/cn` ... run as the actor's character straight through the game inbox
//! (`AdminCmd::RunLine`, no HTTP). Plan step 3 replaces most of them with direct presets.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use serde_json::{Value, json};

/// Runs `line` and settles until no event about the actor for 2 ticks (at most 30).
pub fn line(a: &mut Actor<'_>, line: &str) -> Result<Report, Failure> {
    let l = line.to_owned();
    a.run("gm.line", move |a| {
        let mark = a.log.len();
        let start = a.now();
        let out = a.gm(&l)?;
        let s = a.settle(mark, 30, Some(2), |_, _| None)?;
        let mut s = Settled::new(s.outcome, s.ticks, start).with(json!({"lines": out}));
        if s.outcome == Outcome::Idle {
            s.outcome = Outcome::Done("ran".to_owned());
        }
        Ok(s)
    })
}

fn verb_line(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let l = args::str(a, v, "gm.line", "line")?.to_owned();
    line(a, &l)
}

/// Registers `gm.line`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "gm.line",
        help: "run a GM command line as the actor (/lv mercenary 20, /ci <item> <n>, /cn <monster> <n> 0, /ok ...)",
        args: const { &[Arg::req("line", Kind::Str, "the command line (/lv mercenary 20)")] },
        run: verb_line,
    });
}
