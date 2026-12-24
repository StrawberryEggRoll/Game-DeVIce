//! A room on the internet: who has its code finds it.
use std::time::Duration;

use argon2::{Algorithm, Argon2, Params, Version};
use iroh::address_lookup::{DnsAddressLookup, PkarrPublisher, PkarrResolver};
use iroh::endpoint::{Endpoint, QuicTransportConfig, default_relay_mode, presets};
use iroh::{SecretKey, endpoint::BindError};

/// Without 0 and O, 1, I and L.
const LETTERS: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const SIZE: usize = 8;

/// A new code.
pub fn code() -> Vec<u8> {
    let mut code = Vec::with_capacity(SIZE);
    while code.len() < SIZE {
        let mut b = [0];
        getrandom::fill(&mut b).expect("the system has random numbers");
        // The last few would make some letters more likely than others.
        if usize::from(b[0]) < 256 / LETTERS.len() * LETTERS.len() {
            code.push(LETTERS[usize::from(b[0]) % LETTERS.len()]);
        }
    }
    code
}

/// What someone has typed in, or None if that can't be one.
pub fn read(typed: &[u8]) -> Option<Vec<u8>> {
    let code: Vec<u8> = typed.iter().filter(|c| !matches!(c, b'-' | b' ')).map(u8::to_ascii_uppercase).collect();
    (code.len() == SIZE && code.iter().all(|c| LETTERS.contains(c))).then_some(code)
}

/// What the code stands for.
pub struct Secret {
    /// Whoever opens the room is known by this, so the code alone is enough to find it.
    pub key: SecretKey,
    /// Said first by both, over the encrypted connection. The room's address can be seen on the way there, this can't.
    pub word: [u8; 16],
}

impl Secret {
    /// Made slow on purpose: a third of a second for one, far too long to try them all.
    pub fn of(code: &[u8]) -> Self {
        let hash = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(64 * 1024, 3, 1, Some(48)).expect("good numbers"));
        let mut out = [0; 48];
        hash.hash_password_into(code, b"Game DeVIce link cable 1", &mut out).expect("a hash of this size");
        let (key, word) = out.split_at(32);
        Self { key: SecretKey::from_bytes(key.try_into().expect("32 bytes")), word: word.try_into().expect("16 bytes") }
    }
}

/// This computer's end. With a key it is the room's and can be found; `hidden` = everything goes over the relay.
pub async fn endpoint(room: Option<SecretKey>, hidden: bool, way: &[u8]) -> Result<Endpoint, BindError> {
    let transport = QuicTransportConfig::builder().keep_alive_interval(Duration::from_secs(2)).build();
    let mut b = Endpoint::builder(presets::Minimal).relay_mode(default_relay_mode()).alpns(vec![way.to_vec()]).transport_config(transport);
    b = match room {
        // Only which relay it is at, not its address.
        Some(key) => b.secret_key(key).address_lookup(PkarrPublisher::n0_dns()),
        None => b.address_lookup(PkarrResolver::n0_dns()).address_lookup(DnsAddressLookup::n0_dns()),
    };
    if hidden {
        b = b.clear_ip_transports();
    }
    b.bind().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        let c = code();
        assert_eq!(read(&c), Some(c.clone()));
        let typed = format!("{}-{} ", String::from_utf8_lossy(&c[..4]).to_lowercase(), String::from_utf8_lossy(&c[4..]));
        assert_eq!(read(typed.as_bytes()), Some(c));
        assert_eq!(read(b"ABCDEFG"), None);
        assert_eq!(read(b"ABCDEFG0"), None);
        let (a, b) = (Secret::of(b"ABCDEFGH"), Secret::of(b"ABCDEFGJ"));
        assert_eq!(a.key.public(), Secret::of(b"ABCDEFGH").key.public());
        assert_ne!(a.key.public(), b.key.public());
        assert_ne!(a.word, b.word);
    }

    /// Over the internet (`--ignored`): whoever hides its address says it to nobody, neither to the other player nor where the room
    /// can be found. For comparison: without that the other one does learn it.
    #[tokio::test]
    #[ignore]
    async fn a_hidden_address_stays_hidden() {
        for hidden in [[true, false], [false, true], [true, true], [false, false]] {
            let key = Secret::of(&code()).key;
            let host = endpoint(Some(key.clone()), hidden[0], b"test").await.unwrap();
            host.online().await;
            let guest = endpoint(None, hidden[1], b"test").await.unwrap();
            let comes = host.clone();
            let accept = tokio::spawn(async move { comes.accept().await.unwrap().await.unwrap() });
            let there = loop {
                match guest.connect(key.public(), b"test").await {
                    Ok(c) => break c,
                    Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
                }
            };
            let here = accept.await.unwrap();
            // Time enough to try all ways.
            tokio::time::sleep(Duration::from_secs(12)).await;
            let mut known = Vec::new();
            for (who, by) in [(&host, &guest), (&guest, &host)] {
                let info = by.remote_info(who.id()).await.expect("they are connected");
                known.push(info.addrs().filter(|a| !a.addr().is_relay()).count());
            }
            let said = [&host, &guest].map(|e| e.addr().ip_addrs().count());
            let direct = [&there, &here].map(|c| c.paths().iter().any(|p| !p.is_relay()));
            println!("hidden {hidden:?}: addresses that the other one knows {known:?}, that it would say {said:?}, a direct way {direct:?}");
            for i in 0..2 {
                assert!(!hidden[i] || known[i] == 0 && said[i] == 0, "side {i} of {hidden:?}");
            }
            assert_eq!(known.iter().all(|n| *n > 0), hidden == [false, false]);
            host.close().await;
            guest.close().await;
        }
    }
}
