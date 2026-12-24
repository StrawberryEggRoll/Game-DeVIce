//! The messages on their way: each arrives once and in order, whatever happens to the connection under them.
use std::collections::VecDeque;

#[derive(Default)]
pub struct Flow {
    /// What the other side hasn't confirmed yet. The first of them has the number `first`.
    kept: VecDeque<Vec<u8>>,
    first: u64,
    got: u64,
    told: u64,
}

/// More than could ever be on its way: while nothing comes back the Game Boys stand still.
const MOST: usize = 1 << 16;

impl Flow {
    /// False = the other side has confirmed nothing for much too long.
    pub fn say(&mut self, message: Vec<u8>) -> bool {
        self.kept.push_back(message);
        self.kept.len() <= MOST
    }

    /// Nothing has gone either way so far.
    pub fn is_new(&self) -> bool {
        self.first == 0 && self.kept.is_empty() && self.got == 0
    }

    pub fn heard(&mut self) {
        self.got += 1;
    }

    /// So many messages have come from the other side.
    pub fn got(&self) -> u64 {
        self.got
    }

    pub fn unconfirmed(&self) -> u64 {
        self.got - self.told
    }

    /// The same, to be told to it now.
    pub fn confirm(&mut self) -> u64 {
        self.told = self.got;
        self.got
    }

    /// The other side has got so many. False = that can't be.
    pub fn confirmed(&mut self, n: u64) -> bool {
        let Some(new) = n.checked_sub(self.first).and_then(|k| usize::try_from(k).ok()).filter(|k| *k <= self.kept.len()) else {
            return false;
        };
        self.kept.drain(..new);
        self.first = n;
        true
    }

    /// A new connection to it: all that it hasn't got yet.
    pub fn from(&mut self, n: u64) -> Option<impl Iterator<Item = &Vec<u8>>> {
        self.confirmed(n).then(|| self.kept.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_connection_loses_nothing() {
        let (mut a, mut b) = (Flow::default(), Flow::default());
        assert!(a.is_new());
        for i in 0..5u8 {
            a.say(vec![i]);
        }
        // Three arrive, two of them are confirmed, then the connection is gone.
        for _ in 0..2 {
            b.heard();
        }
        let n = b.confirm();
        assert!(a.confirmed(n));
        b.heard();
        assert_eq!(b.unconfirmed(), 1);
        a.say(vec![5]);
        let left: Vec<u8> = a.from(b.got()).unwrap().map(|m| m[0]).collect();
        assert_eq!(left, [3, 4, 5]);
        assert!(!a.is_new() && !b.is_new());
    }

    #[test]
    fn what_cant_be_is_refused() {
        let mut a = Flow::default();
        a.say(vec![1]);
        assert!(!a.confirmed(2));
        assert!(a.confirmed(1));
        assert!(!a.confirmed(0), "it had one already");
        assert!(a.from(7).is_none());
    }

    #[test]
    fn whoever_never_confirms_is_given_up() {
        let mut a = Flow::default();
        assert!((0..MOST).all(|_| a.say(vec![1; 19])));
        assert!(!a.say(vec![1]));
    }
}
