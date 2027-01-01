//! Whether a process is one of a box, and the only order in which one may be
//! signalled. Questions only: there is no signal call in this file.
//!
//! The system answers "denied" about an id that does not exist, a reaped one
//! and a zombie, so a "denied" alone says nothing (N15). Any doubt means: not
//! ours.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

const FILTER_PATH: c_int = 1;
const PROC_PIDTBSDINFO: c_int = 3;
const SZOMB: u32 = 5;

unsafe extern "C" {
    /// Of the system library: whether the sandbox of `pid` lets it do
    /// `operation` on a path. 0 is yes, 1 is no.
    fn sandbox_check(pid: c_int, operation: *const c_char, filter: c_int, ...) -> c_int;
    fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buffer: *mut c_void, size: c_int)
    -> c_int;
}

/// What names one box.
pub struct Marks {
    /// A file the box may read.
    pub mark_in: CString,
    /// A file the box may not read.
    pub mark_out: CString,
    /// No process started before this (microseconds since 1970) is the box's:
    /// the box was not there yet. The second proof, beside the marks.
    pub born_after: u64,
}

/// A process that lives, as the system describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Living {
    /// Microseconds since 1970. With the id, it names one process.
    pub start: u64,
    /// The program's name; no arguments, no environment.
    pub name: String,
}

/// The questions to the system, so that tests can stand in for it.
pub trait System {
    /// `None` for an id that is not used, a zombie, and whenever the system
    /// does not describe the process.
    fn living(&mut self, pid: i32) -> Option<Living>;
    fn may_read(&mut self, pid: i32, path: &CStr) -> Option<bool>;
}

/// The process of `pid`, if it is one of the box. It must live before the first
/// question and be the same one after the last, so that every answer is about
/// it. It must be denied the mark outside before and after it may read the mark
/// inside: a program that is just putting itself in a sandbox may read both at
/// first, and a profile once applied does not change.
pub fn proof(system: &mut impl System, pid: i32, marks: &Marks) -> Option<Living> {
    marked(system, pid, marks).filter(|found| found.start >= marks.born_after)
}

/// A process that answers to the marks as one of the box does, but is described
/// as older than the box, as after the clock was set back (N19). It gets no
/// signal, and the box must not be called empty.
pub fn unproven(system: &mut impl System, pid: i32, marks: &Marks) -> bool {
    marked(system, pid, marks).is_some_and(|found| found.start < marks.born_after)
}

/// The questions about the marks, about one process from first to last.
fn marked(system: &mut impl System, pid: i32, marks: &Marks) -> Option<Living> {
    if pid <= 1 {
        return None;
    }
    let before = system.living(pid)?;
    if system.may_read(pid, &marks.mark_out) != Some(false)
        || system.may_read(pid, &marks.mark_in) != Some(true)
        || system.may_read(pid, &marks.mark_out) != Some(false)
    {
        return None;
    }
    (system.living(pid)?.start == before.start).then_some(before)
}

/// The one way to a signal: the proof, the start time once more, then `send`.
/// Says whether `send` was called.
pub fn strike<S: System>(
    system: &mut S,
    pid: i32,
    marks: &Marks,
    send: impl FnOnce(i32, &Living),
) -> bool {
    let Some(found) = proof(system, pid, marks) else {
        return false;
    };
    if system.living(pid).map(|now| now.start) != Some(found.start) {
        return false;
    }
    send(pid, &found);
    true
}

pub struct Mac;

impl System for Mac {
    fn living(&mut self, pid: i32) -> Option<Living> {
        // `struct proc_bsdinfo`: 136 bytes. The state is the second number, the
        // names are at bytes 48 and 64, the start is last.
        let mut info = [0u64; 17];
        // SAFETY: the buffer is 136 bytes; 1 asks for zombies too.
        let size = unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 1, info.as_mut_ptr().cast(), 136) };
        let start = info[15] * 1_000_000 + info[16];
        if size < 136 || (info[0] >> 32) as u32 == SZOMB || start == 0 {
            return None;
        }
        let bytes: Vec<u8> = info.iter().flat_map(|n| n.to_le_bytes()).collect();
        let text = |from: usize, to: usize| -> String {
            bytes[from..to]
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| {
                    if b.is_ascii_graphic() {
                        char::from(b)
                    } else {
                        '_'
                    }
                })
                .collect()
        };
        let name = Some(text(64, 96))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| text(48, 64));
        Some(Living { start, name })
    }

    fn may_read(&mut self, pid: i32, path: &CStr) -> Option<bool> {
        // SAFETY: both texts end in a zero byte and live through the call; the
        // path filter takes one pointer as its argument.
        let answer =
            unsafe { sandbox_check(pid, c"file-read-data".as_ptr(), FILTER_PATH, path.as_ptr()) };
        match answer {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an id is at one moment.
    #[derive(Clone, Copy)]
    enum State {
        /// Not born, a zombie or reaped: not described, "denied" to everything.
        Nobody,
        /// Lives, no sandbox: may read everything.
        Free(u64),
        /// Lives in this box.
        Ours(u64),
        /// Lives in another sandbox that denies both marks.
        Other(u64),
        /// Lives, and the system gives no answer about its sandbox.
        Mute(u64),
    }
    use State::{Free, Mute, Nobody, Other, Ours};

    /// Stands in for the system: each question moves one step through `states`,
    /// the last of which stays.
    struct Fake {
        states: Vec<State>,
        asked: usize,
    }

    impl Fake {
        fn next(&mut self) -> State {
            let state = self.states[self.asked.min(self.states.len() - 1)];
            self.asked += 1;
            state
        }
    }

    impl System for Fake {
        fn living(&mut self, _: i32) -> Option<Living> {
            match self.next() {
                Nobody => None,
                Free(start) | Ours(start) | Other(start) | Mute(start) => Some(Living {
                    start,
                    name: "made-up".into(),
                }),
            }
        }

        fn may_read(&mut self, _: i32, path: &CStr) -> Option<bool> {
            match self.next() {
                Nobody | Other(_) => Some(false),
                Free(_) => Some(true),
                Ours(_) => Some(path == c"in"),
                Mute(_) => None,
            }
        }
    }

    fn marks(born_after: u64) -> Marks {
        Marks {
            mark_in: c"in".into(),
            mark_out: c"out".into(),
            born_after,
        }
    }

    /// Whether `strike` sends, for an id that goes through these states.
    fn struck(states: &[State]) -> bool {
        let mut sent = 0;
        let mut fake = Fake {
            states: states.to_vec(),
            asked: 0,
        };
        let did = strike(&mut fake, 42, &marks(10), |_, _| sent += 1);
        assert_eq!(did, sent == 1);
        did
    }

    #[test]
    fn a_process_of_the_box_is_struck() {
        assert!(struck(&[Ours(20)]));
    }

    #[test]
    fn nobody_and_others_are_never_struck() {
        for state in [Nobody, Free(20), Other(20), Mute(20)] {
            assert!(!struck(&[state]));
        }
    }

    /// N15: born, gone, sandboxed or replaced between any two questions. The six
    /// questions are: living, out, in, out, living, living.
    #[test]
    fn a_change_between_any_two_questions_sends_nothing() {
        for at in 1..6 {
            let then = |first: State, second: State| {
                let mut states = vec![first; at];
                states.push(second);
                struck(&states)
            };
            assert!(!then(Nobody, Free(20)), "born free before {at}");
            assert!(!then(Nobody, Ours(20)), "born in the box before {at}");
            assert!(!then(Ours(20), Nobody), "gone before {at}");
            assert!(!then(Ours(20), Free(30)), "id used again before {at}");
            assert!(
                !then(Ours(20), Ours(30)),
                "id used again, ours, before {at}"
            );
        }
        // A program that was free and then puts itself in a sandbox.
        for at in 1..6 {
            let mut states = vec![Free(20); at];
            states.push(Other(20));
            assert!(!struck(&states), "its own sandbox before {at}");
        }
    }

    #[test]
    fn a_process_older_than_the_box_is_never_struck() {
        assert!(!struck(&[Ours(9)]));
        assert!(struck(&[Ours(10)]));
    }

    /// N19: a clock set back makes a box process look older than its box. It
    /// gets no signal, and it is not nobody either.
    #[test]
    fn a_marked_process_older_than_the_box_is_unproven() {
        let asked = |state, born_after| {
            let mut fake = Fake {
                states: vec![state],
                asked: 0,
            };
            unproven(&mut fake, 42, &marks(born_after))
        };
        assert!(asked(Ours(9), 10));
        assert!(!struck(&[Ours(9)]));
        assert!(!asked(Ours(10), 10));
        for state in [Nobody, Free(9), Other(9), Mute(9)] {
            assert!(!asked(state, 10));
        }
    }

    #[test]
    fn process_one_and_below_are_never_struck() {
        for pid in [-1, 0, 1] {
            let mut fake = Fake {
                states: vec![Ours(20)],
                asked: 0,
            };
            assert!(proof(&mut fake, pid, &marks(0)).is_none());
        }
    }
}
