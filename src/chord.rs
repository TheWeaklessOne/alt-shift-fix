//! Alt+Shift chord recognition with no Windows calls: feed key events in,
//! get actions out. The rules copy the Windows input-language hotkey:
//! - the chord arms when the second of Alt and Shift goes down;
//! - the layout switches as soon as either key is released, so holding Shift
//!   and tapping Alt (or the reverse) switches on every tap;
//! - a new key-down while armed cancels it (Alt+Shift+Tab); keys held from
//!   before the chord, such as W in a game, do not, and neither do their
//!   auto-repeat key-downs;
//! - Ctrl or Win held blocks it, so Ctrl+Alt+Shift shortcuts are left alone.

use std::collections::{HashMap, HashSet};

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
/// Unassigned key the program sends to stop a lone Alt from opening a menu.
pub const VK_MASK: u16 = 0xE8;

/// A key that went down this long ago and that Windows reports as up is
/// treated as released (its key-up was lost).
pub const STALE_MS: u64 = 500;

/// What to do after a key event. Both can be set (Alt released last).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Action {
    /// Send the mask key now, from the hook: Shift was down first and this
    /// Alt is going up, so the app would otherwise see a lone Alt press and
    /// open its menu bar. Keys sent from inside a low-level hook reach the
    /// app before the event being handled, so the app sees
    /// Alt-down, mask, Alt-up. Sent at Alt-down, the mask would land before
    /// the Alt and not mask it.
    pub mask: bool,
    /// Switch to the next layout.
    pub switch: bool,
}

#[derive(Default)]
pub struct Chord {
    /// Keys currently down -> time of their first key-down (ms).
    down: HashMap<u16, u64>,
    /// Keys Windows reported as up at the last resync; dropped if still up
    /// at the next one.
    suspects: HashSet<u16>,
    armed: bool,
    /// The Alt that armed the chord while Shift was already down: mask it
    /// when it goes up.
    mask_alt: Option<u16>,
}

/// Injected events sometimes use the generic codes; the hook reports real
/// keys with the left/right ones.
fn normalize(vk: u16) -> u16 {
    match vk {
        VK_SHIFT => VK_LSHIFT,
        VK_CONTROL => VK_LCONTROL,
        VK_MENU => VK_LMENU,
        other => other,
    }
}

pub fn is_alt(vk: u16) -> bool {
    vk == VK_LMENU || vk == VK_RMENU
}
pub fn is_shift(vk: u16) -> bool {
    vk == VK_LSHIFT || vk == VK_RSHIFT
}
/// Held with Alt+Shift, these make it a different shortcut (as in Windows).
const BLOCKERS: [u16; 4] = [VK_LCONTROL, VK_RCONTROL, VK_LWIN, VK_RWIN];

/// kbd.h SCANCODE_SIMULATED: set in the scan code of keys the keyboard
/// layout made up.
const SCANCODE_SIMULATED: u32 = 0x200;

/// With NumLock on, Shift+Numpad4 makes the keyboard layout send a fake
/// Shift-up before the numpad key and a fake Shift-down after it. Their scan
/// code has SCANCODE_SIMULATED set (0x22A, 0x236). The extended flag does not
/// tell them apart: every real right Shift carries it.
pub fn is_fake_shift(vk: u16, scan_code: u32) -> bool {
    is_shift(normalize(vk)) && scan_code & SCANCODE_SIMULATED != 0
}

impl Chord {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    #[cfg(test)]
    pub fn held_count(&self) -> usize {
        self.down.len()
    }

    pub fn is_down(&self, vk: u16) -> bool {
        self.down.contains_key(&normalize(vk))
    }

    fn any(&self, f: fn(u16) -> bool) -> bool {
        self.down.keys().any(|&vk| f(vk))
    }

    /// One key event. `now` is a millisecond clock (the event time).
    /// `held(vk)` says whether Windows has that key down (GetAsyncKeyState;
    /// inside the hook it covers every earlier event). Whether the chord arms
    /// is decided from it, not from the keys this hook saw: another program's
    /// hook may swallow a key after this one saw it (a remapper that turns
    /// Win into Alt), and a key held across a hook reinstall was never seen.
    pub fn key(&mut self, vk: u16, is_down: bool, now: u64, held: impl Fn(u16) -> bool) -> Action {
        let vk = normalize(vk);
        let mut out = Action::default();
        // The program's own mask key never gets here (the hook skips its
        // marked events). Another program's mask key (vkE8, sent by
        // AutoHotkey after an Alt+Shift hotkey of its own) is a new key like
        // any other and cancels the chord.
        if vk == 0 {
            return out;
        }
        self.suspects.remove(&vk);
        if is_down {
            if self.down.contains_key(&vk) {
                return out; // auto-repeat: not a new key
            }
            self.down.insert(vk, now);
            if !(is_alt(vk) || is_shift(vk)) {
                self.armed = false; // a new key-down cancels the chord
                return out;
            }
            let was_armed = self.armed;
            let alt = is_alt(vk) || held(VK_LMENU) || held(VK_RMENU);
            let shift = is_shift(vk) || held(VK_LSHIFT) || held(VK_RSHIFT);
            let blocker = BLOCKERS.into_iter().any(&held);
            self.armed = alt && shift && !blocker;
            if self.armed && !was_armed && is_alt(vk) {
                self.mask_alt = Some(vk);
            }
        } else {
            self.down.remove(&vk);
            if self.mask_alt == Some(vk) {
                self.mask_alt = None;
                out.mask = true;
            }
            if (is_alt(vk) || is_shift(vk)) && self.armed {
                self.armed = false;
                out.switch = true;
            }
        }
        out
    }

    /// A key Windows reports down that the hook never saw (it was held when
    /// the hook was installed): track it as held, without arming anything.
    pub fn seed(&mut self, vk: u16, now: u64) {
        self.down.entry(normalize(vk)).or_insert(now);
    }

    /// Drop keys whose key-up was lost (secure desktop, UAC prompt, a hook
    /// that missed it). `still_down(vk)` asks Windows for the physical state.
    /// Keys pressed in the last STALE_MS are left alone, and a key must be
    /// seen up on two checks in a row, so a key-up still queued behind this
    /// check is not taken for a lost one.
    pub fn resync(&mut self, now: u64, still_down: impl Fn(u16) -> bool) {
        let suspects = &mut self.suspects;
        self.down.retain(|&vk, &mut since| {
            if now.saturating_sub(since) <= STALE_MS || still_down(vk) {
                suspects.remove(&vk);
                true
            } else {
                suspects.insert(vk) // false the second time in a row: drop it
            }
        });
        self.suspects.retain(|vk| self.down.contains_key(vk));
        if self.mask_alt.is_some_and(|vk| !self.down.contains_key(&vk)) {
            self.mask_alt = None;
        }
        if !(self.any(is_alt) && self.any(is_shift)) {
            self.armed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const A: u16 = VK_LMENU;
    const RA: u16 = VK_RMENU;
    const S: u16 = VK_LSHIFT;
    const RS: u16 = VK_RSHIFT;
    const C: u16 = VK_LCONTROL;
    const W: u16 = 0x57;
    const TAB: u16 = 0x09;

    /// Runs "+X" (down) / "-X" (up) steps 10 ms apart, returns switches and
    /// masks. Windows sees the same keys as the hook.
    fn run(steps: &[(u16, bool)]) -> (usize, usize) {
        run_swallowed(steps, &[])
    }

    /// Same, but another hook behind this one swallows `swallowed`: this hook
    /// sees those keys, Windows never has them down.
    fn run_swallowed(steps: &[(u16, bool)], swallowed: &[u16]) -> (usize, usize) {
        let mut c = Chord::new();
        let mut windows: HashSet<u16> = HashSet::new();
        let (mut sw, mut mask) = (0, 0);
        for (i, &(vk, down)) in steps.iter().enumerate() {
            let a = c.key(vk, down, i as u64 * 10, |k| windows.contains(&k));
            sw += a.switch as usize;
            mask += a.mask as usize;
            let vk = normalize(vk);
            if down && !swallowed.contains(&vk) {
                windows.insert(vk);
            } else if !down {
                windows.remove(&vk);
            }
        }
        (sw, mask)
    }

    /// One event, Windows having down what this chord has down.
    fn k(c: &mut Chord, vk: u16, down: bool, now: u64) -> Action {
        let snap: HashSet<u16> = c.down.keys().copied().collect();
        c.key(vk, down, now, |x| snap.contains(&x))
    }

    #[test]
    fn remapped_win_to_alt_switches() {
        // PowerToys/AutoHotkey behind this hook: physical LWin is swallowed
        // and an LAlt injected. Windows switches on that Alt+Shift.
        const LWIN: u16 = VK_LWIN;
        assert_eq!(
            run_swallowed(&[d(LWIN), d(A), d(S), u(S), u(LWIN), u(A)], &[LWIN]).0,
            1
        );
    }

    #[test]
    fn alt_remapped_to_another_key_does_not_switch() {
        // Right Alt remapped to Backspace: Windows never has an Alt down.
        const BACK: u16 = 0x08;
        assert_eq!(
            run_swallowed(&[d(RA), d(BACK), d(S), u(S), u(RA), u(BACK)], &[RA]).0,
            0
        );
    }
    fn d(vk: u16) -> (u16, bool) {
        (vk, true)
    }
    fn u(vk: u16) -> (u16, bool) {
        (vk, false)
    }

    #[test]
    fn together() {
        assert_eq!(run(&[d(A), d(S), u(S), u(A)]).0, 1);
        assert_eq!(run(&[d(S), d(A), u(A), u(S)]).0, 1);
        assert_eq!(run(&[d(A), d(S), u(A), u(S)]).0, 1);
    }

    #[test]
    fn hold_shift_tap_alt_switches_each_tap_and_masks() {
        assert_eq!(
            run(&[d(S), d(A), u(A), d(A), u(A), d(A), u(A), u(S)]),
            (3, 3)
        );
    }

    #[test]
    fn shift_first_and_released_first_still_masks_alt() {
        // Shift-up is not a key-down, so the app would open its menu on Alt-up.
        assert_eq!(run(&[d(S), d(A), u(S), u(A)]), (1, 1));
    }

    #[test]
    fn mask_comes_with_alt_up_not_alt_down() {
        let mut c = Chord::new();
        k(&mut c, S, true, 0);
        assert_eq!(k(&mut c, A, true, 10), Action::default());
        let up = k(&mut c, A, false, 20);
        assert!(up.mask && up.switch);
    }

    #[test]
    fn seeded_key_counts_as_held_without_switching() {
        let mut c = Chord::new();
        c.seed(S, 0);
        assert!(!k(&mut c, A, true, 10).switch);
        assert!(k(&mut c, A, false, 20).switch);
    }

    #[test]
    fn hold_alt_tap_shift_switches_each_tap_without_mask() {
        assert_eq!(run(&[d(A), d(S), u(S), d(RS), u(RS), u(A)]), (2, 0));
    }

    #[test]
    fn right_alt_and_right_shift() {
        assert_eq!(run(&[d(RA), d(RS), u(RS), u(RA)]).0, 1);
    }

    #[test]
    fn new_key_cancels() {
        assert_eq!(run(&[d(A), d(S), d(TAB), u(TAB), u(S), u(A)]).0, 0);
    }

    #[test]
    fn ctrl_blocks() {
        assert_eq!(run(&[d(C), d(A), d(S), u(S), u(A), u(C)]).0, 0);
        assert_eq!(run(&[d(A), d(S), d(C), u(C), u(S), u(A)]).0, 0);
    }

    #[test]
    fn lone_keys_do_nothing() {
        assert_eq!(run(&[d(S), u(S), d(A), u(A)]), (0, 0));
    }

    #[test]
    fn key_held_before_chord_does_not_block() {
        assert_eq!(run(&[d(W), d(A), d(S), u(S), u(A), u(W)]).0, 1);
    }

    #[test]
    fn auto_repeat_of_held_key_does_not_cancel() {
        // W held in a game keeps sending key-downs.
        assert_eq!(
            run(&[d(W), d(A), d(W), d(S), d(W), u(S), d(W), u(A), u(W)]).0,
            1
        );
    }

    #[test]
    fn auto_repeat_of_alt_or_shift_keeps_chord() {
        assert_eq!(run(&[d(S), d(A), d(A), d(A), d(S), u(A), u(S)]), (1, 1));
    }

    #[test]
    fn both_shifts_then_alt() {
        assert_eq!(run(&[d(S), d(RS), u(RS), d(A), u(A), u(S)]).0, 1);
    }

    #[test]
    fn foreign_mask_key_cancels() {
        assert_eq!(run(&[d(S), d(A), d(VK_MASK), u(VK_MASK), u(A), u(S)]).0, 0);
    }

    #[test]
    fn fake_shift_by_scan_code_not_extended_flag() {
        assert!(!is_fake_shift(VK_RSHIFT, 0x36)); // real right Shift
        assert!(!is_fake_shift(VK_LSHIFT, 0x2A)); // real left Shift
        assert!(is_fake_shift(VK_LSHIFT, 0x22A)); // fake left Shift (NumLock)
        assert!(is_fake_shift(VK_RSHIFT, 0x236)); // fake right Shift
        assert!(is_fake_shift(VK_SHIFT, 0x22A));
        assert!(!is_fake_shift(VK_LMENU, 0x238));
    }

    #[test]
    fn generic_codes_from_injected_events() {
        assert_eq!(
            run(&[d(VK_MENU), d(VK_SHIFT), u(VK_SHIFT), u(VK_MENU)]).0,
            1
        );
        assert_eq!(
            run(&[d(VK_CONTROL), d(A), d(S), u(S), u(A), u(VK_CONTROL)]).0,
            0
        );
    }

    #[test]
    fn duplicate_events_are_harmless() {
        // While the hook is being reinstalled both hooks see each event.
        assert_eq!(run(&[d(A), d(A), d(S), d(S), u(S), u(S), u(A), u(A)]).0, 1);
    }

    #[test]
    fn resync_drops_lost_key_up() {
        let mut c = Chord::new();
        k(&mut c, C, true, 0); // Ctrl's key-up gets lost
        c.resync(1000, |_| false);
        assert_eq!(c.held_count(), 1, "one check is not enough");
        c.resync(2000, |_| false);
        assert_eq!(c.held_count(), 0);
        k(&mut c, A, true, 2010);
        k(&mut c, S, true, 2020);
        assert!(k(&mut c, S, false, 2030).switch);
    }

    #[test]
    fn key_up_queued_behind_resync_still_switches() {
        // Both keys held > STALE_MS; Shift is released and Windows already
        // reports it up, but its key-up event arrives after the check.
        let mut c = Chord::new();
        k(&mut c, A, true, 0);
        k(&mut c, S, true, 0);
        c.resync(1000, |vk| vk == A);
        assert!(c.armed());
        assert!(k(&mut c, S, false, 1001).switch);
    }

    #[test]
    fn suspect_cleared_when_key_seen_again() {
        let mut c = Chord::new();
        k(&mut c, C, true, 0);
        c.resync(1000, |_| false);
        c.resync(2000, |_| true);
        c.resync(3000, |_| false);
        assert_eq!(c.held_count(), 1);
    }

    #[test]
    fn resync_keeps_fresh_and_held_keys() {
        let mut c = Chord::new();
        k(&mut c, A, true, 0);
        k(&mut c, S, true, 900);
        c.resync(1000, |vk| vk == A);
        assert_eq!(c.held_count(), 2);
        assert!(c.armed());
    }

    #[test]
    fn resync_disarms_when_chord_keys_are_gone() {
        let mut c = Chord::new();
        k(&mut c, A, true, 0);
        k(&mut c, S, true, 0);
        c.resync(1000, |_| false);
        c.resync(2000, |_| false);
        assert!(!c.armed());
        assert!(!k(&mut c, A, false, 2010).switch);
    }
}
