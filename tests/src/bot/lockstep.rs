//! `Pace::Lockstep` (Plan/60 §11.3): bots run in lockstep with an in-process `TestServer` whose tick driver is
//! `Manual`, so a run does not depend on timing.
//!
//! One round of the group is one server tick `n`:
//!
//! 1. the members take turns in index order; a member's turn starts with a `ServerTimeReq` echo (the echo is queued
//!    behind the tick's batch on the same ordered socket, so the batch has arrived), then it runs 4 sim frames and
//!    returns to its script;
//! 2. the script runs (it only calls bot methods that end in [`crate::bot::Bot::advance`]);
//! 3. the next `advance` flushes the script's messages with a second `ServerTimeReq` echo (the gateway answers only
//!    after every earlier message of the socket reached the game inbox) and hands the turn to the next member;
//! 4. when the last member handed on, the group runs `step_ticks(1)` and the next round starts at member 0.
//!
//! Because exactly one member acts at a time, the order in which the server sees the messages of a tick is the
//! member order: two runs of the same scripts produce identical message logs.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// The tick function of the group (runs one server tick and returns when it completed).
pub type Ticker = Arc<dyn Fn() -> anyhow::Result<()> + Send + Sync>;

/// How many inputs wait in the game thread's inbox right now (a member that sent `EnterWorld` waits until its join
/// has arrived there, so that the tick that picks it up is the same in every run).
pub type Probe = Arc<dyn Fn() -> usize + Send + Sync>;

struct State {
    /// Members still taking part (by index).
    active: Vec<bool>,
    /// The member whose turn it is.
    turn: usize,
    /// Rounds completed (server ticks run by the group).
    ticks: u64,
    /// A failure of the ticker, reported to every member.
    failed: Option<String>,
}

/// The ticker of a manually ticked in-process server (`TickDriverKind::Manual`).
pub fn server_ticker(server: Arc<crate::TestServer>) -> Ticker {
    Arc::new(move || server.step_ticks(1))
}

/// The inbox probe of a manually ticked in-process server.
pub fn server_probe(server: Arc<crate::TestServer>) -> Probe {
    Arc::new(move || server.game_inbox_len())
}

/// Runs `n` server ticks in one request (`TestServer::step_ticks`): the fast-forward of [`LockstepGroup::skip_ticks`].
pub type BulkTicker = Arc<dyn Fn(u32) -> anyhow::Result<()> + Send + Sync>;

/// The group of bots of one lockstep run.
pub struct LockstepGroup {
    ticker: Ticker,
    bulk: Option<BulkTicker>,
    probe: Option<Probe>,
    state: Mutex<State>,
    notify: Notify,
}

/// One bot's seat in a group.
#[derive(Clone)]
pub struct LockMember {
    /// The group.
    pub group: Arc<LockstepGroup>,
    /// The seat (the bot order of the run).
    pub index: usize,
}

impl LockstepGroup {
    /// A group of `members` bots over `ticker`.
    pub fn new(members: usize, ticker: Ticker) -> Arc<LockstepGroup> {
        Self::build(members, ticker, None)
    }

    /// A group with an inbox probe (the lobby flow of an `EnterWorld` runs on the real clock; see [`Probe`]).
    pub fn with_probe(members: usize, ticker: Ticker, probe: Probe) -> Arc<LockstepGroup> {
        Self::build(members, ticker, Some(probe))
    }

    /// The group of a manually ticked in-process server: ticker and inbox probe.
    pub fn for_server(members: usize, server: &Arc<crate::TestServer>) -> Arc<LockstepGroup> {
        let bulk: BulkTicker = {
            let server = Arc::clone(server);
            Arc::new(move |n| server.step_ticks(n))
        };
        Arc::new(LockstepGroup {
            ticker: server_ticker(Arc::clone(server)),
            bulk: Some(bulk),
            probe: Some(server_probe(Arc::clone(server))),
            state: Mutex::new(State {
                active: vec![true; members],
                turn: 0,
                ticks: 0,
                failed: None,
            }),
            notify: Notify::new(),
        })
    }

    fn build(members: usize, ticker: Ticker, probe: Option<Probe>) -> Arc<LockstepGroup> {
        Arc::new(LockstepGroup {
            ticker,
            bulk: None,
            probe,
            state: Mutex::new(State {
                active: vec![true; members],
                turn: 0,
                ticks: 0,
                failed: None,
            }),
            notify: Notify::new(),
        })
    }

    /// The seat of member `index`.
    pub fn member(self: &Arc<Self>, index: usize) -> LockMember {
        LockMember {
            group: Arc::clone(self),
            index,
        }
    }

    /// The inputs waiting in the game inbox (`None` without a probe).
    pub fn inbox_len(&self) -> Option<usize> {
        self.probe.as_ref().map(|p| p())
    }

    /// Server ticks the group has run.
    pub fn ticks(&self) -> u64 {
        self.lock().ticks
    }

    /// Runs `n` server ticks without any round of the bots, as fast as the server goes (an hour of game time is 54 000 ticks, which
    /// the rounds of a debug build need 8 minutes for). It must be called by the member whose turn it is (from its script): the
    /// others wait for their turn. The members' clocks do not follow the jump (a bot that stands still does not care).
    pub fn skip_ticks(&self, n: u32) -> anyhow::Result<()> {
        // a long run blocks this thread: let the runtime move its other tasks (the sockets of the bots) away
        let run = || -> anyhow::Result<()> {
            match &self.bulk {
                Some(bulk) => bulk(n),
                None => (0..n).try_for_each(|_| (self.ticker)()),
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(run)?;
            }
            _ => run()?,
        }
        self.lock().ticks += u64::from(n);
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn next_active(s: &State, after: usize) -> Option<usize> {
        (after + 1..s.active.len()).find(|i| s.active.get(*i).copied().unwrap_or(false))
    }

    fn first_active(s: &State) -> Option<usize> {
        (0..s.active.len()).find(|i| s.active.get(*i).copied().unwrap_or(false))
    }

    /// Hands the turn on after member `index`; the last member of a round runs the tick first.
    pub async fn pass(self: &Arc<Self>, index: usize) {
        let last = {
            let s = self.lock();
            Self::next_active(&s, index).is_none()
        };
        if last {
            let ticker = Arc::clone(&self.ticker);
            let r = tokio::task::spawn_blocking(move || ticker())
                .await
                .map_err(|e| anyhow::anyhow!("tick task: {e}"))
                .and_then(|r| r);
            let mut s = self.lock();
            match r {
                Ok(()) => s.ticks += 1,
                Err(e) => s.failed = Some(format!("{e:#}")),
            }
            s.turn = Self::first_active(&s).unwrap_or(0);
        } else {
            let mut s = self.lock();
            s.turn = Self::next_active(&s, index).unwrap_or(0);
        }
        self.notify.notify_waiters();
    }

    /// Waits until it is member `index`'s turn; `Err` when the ticker failed.
    pub async fn wait_turn(&self, index: usize) -> Result<(), String> {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            // register for the wake-up before the check, so a pass between check and wait is not lost
            notified.as_mut().enable();
            {
                let s = self.lock();
                if let Some(e) = &s.failed {
                    return Err(e.clone());
                }
                if s.turn == index {
                    return Ok(());
                }
            }
            // a lost wake-up must not hang a run: poll every 50 ms as well
            let _ = tokio::time::timeout(Duration::from_millis(50), notified).await;
        }
    }

    /// Member `index` takes no further part (its script ended or the bot was dropped).
    pub fn retire(self: &Arc<Self>, index: usize) {
        let (was_turn, last, others) = {
            let mut s = self.lock();
            if let Some(a) = s.active.get_mut(index) {
                *a = false;
            }
            (
                s.turn == index,
                Self::next_active(&s, index).is_none(),
                s.active.iter().any(|a| *a),
            )
        };
        if !others {
            // the run is over: no tick for nobody
            self.notify.notify_waiters();
        } else if was_turn && !last {
            let mut s = self.lock();
            s.turn = Self::next_active(&s, index).unwrap_or(0);
            drop(s);
            self.notify.notify_waiters();
        } else if was_turn {
            // the retiring member was the last of the round: someone must run the tick; do it on a helper task
            let me = Arc::clone(self);
            if let Ok(h) = tokio::runtime::Handle::try_current() {
                h.spawn(async move { me.pass(index).await });
            }
        } else {
            self.notify.notify_waiters();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Three members run five rounds: in every round they act in member order and the ticker runs once per round,
    /// after the last member's flush.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn members_act_in_order_and_the_last_one_ticks() {
        let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let ticks = Arc::new(AtomicU64::new(0));
        let ticker: Ticker = {
            let (log, ticks) = (Arc::clone(&log), Arc::clone(&ticks));
            Arc::new(move || {
                let n = ticks.fetch_add(1, Ordering::SeqCst) + 1;
                log.lock().unwrap().push(format!("tick {n}"));
                Ok(())
            })
        };
        let group = LockstepGroup::new(3, ticker);
        let mut tasks = Vec::new();
        for i in 0..3usize {
            let m = group.member(i);
            let log = Arc::clone(&log);
            tasks.push(tokio::spawn(async move {
                for round in 0..5u32 {
                    if round > 0 {
                        log.lock().unwrap().push(format!("flush {i}"));
                        m.group.pass(m.index).await;
                    }
                    m.group.wait_turn(m.index).await.unwrap();
                    log.lock().unwrap().push(format!("step {i}"));
                }
                m.group.retire(m.index);
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        let log = log.lock().unwrap().clone();
        // round 0 has no flush and no tick before it; each later round is flush 0..2, tick, step 0..2
        let mut expect: Vec<String> = vec!["step 0".into(), "step 1".into(), "step 2".into()];
        let _ = &mut expect;
        // the steps of round r come in member order
        let steps: Vec<&str> = log
            .iter()
            .map(String::as_str)
            .filter(|l| l.starts_with("step"))
            .collect();
        assert_eq!(steps.len(), 15, "{log:?}");
        for round in steps.chunks(3) {
            assert_eq!(round, ["step 0", "step 1", "step 2"], "{log:?}");
        }
        // a tick follows every flush of member 2 and precedes the next step of member 0
        for (i, l) in log.iter().enumerate() {
            if l == "flush 2" {
                assert!(log[i + 1].starts_with("tick "), "{log:?}");
                assert_eq!(log[i + 2], "step 0", "{log:?}");
            }
        }
        assert_eq!(ticks.load(Ordering::SeqCst), 4, "{log:?}");
    }

    /// A member that retires mid-run does not block the others.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_retired_member_is_skipped() {
        let ticks = Arc::new(AtomicU64::new(0));
        let t2 = Arc::clone(&ticks);
        let group = LockstepGroup::new(
            2,
            Arc::new(move || {
                t2.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        );
        let (a, b) = (group.member(0), group.member(1));
        let ta = tokio::spawn(async move {
            // member 0 acts once and leaves
            a.group.wait_turn(0).await.unwrap();
            a.group.retire(0);
        });
        let tb = tokio::spawn(async move {
            for round in 0..4 {
                if round > 0 {
                    b.group.pass(1).await;
                }
                b.group.wait_turn(1).await.unwrap();
            }
            b.group.retire(1);
        });
        tokio::time::timeout(Duration::from_secs(10), async {
            ta.await.unwrap();
            tb.await.unwrap();
        })
        .await
        .expect("no deadlock");
        assert!(ticks.load(Ordering::SeqCst) >= 3);
    }
}
