use super::*;
use khor_protocol::{InputReceipt, digest};

struct Pending {
    id: u64,
    digest: String,
    grant: String,
}
#[derive(Default)]
pub(super) struct Ledger(BTreeMap<String, Pending>);

impl Ledger {
    pub(super) fn reserve(
        &mut self,
        key: &str,
        grant: &str,
        id: u64,
        bytes: &[u8],
    ) -> Result<(), Failure> {
        if self.0.len() >= 16
            || self.0.contains_key(key)
            || id == 0
            || bytes.is_empty()
            || bytes.len() > 1024
        {
            return Err(Failure::Invalid);
        }
        self.0.insert(
            key.into(),
            Pending {
                id,
                digest: digest(bytes),
                grant: grant.to_owned(),
            },
        );
        Ok(())
    }
    pub(super) fn pending(&self, key: &str) -> Option<u64> {
        self.0.get(key).map(|p| p.id)
    }
    pub(super) fn verify(&self, key: &str, grant: &str) -> Result<u64, Failure> {
        self.0
            .get(key)
            .filter(|p| p.grant == grant)
            .map(|p| p.id)
            .ok_or(Failure::Changed)
    }
    pub(super) fn record(
        &mut self,
        key: &str,
        grant: &str,
        generation: &str,
        receipt: InputReceipt,
    ) -> Result<Frame, Failure> {
        let Some(p) = self.0.get(key) else {
            return Err(Failure::Invalid);
        };
        if p.grant != grant || p.digest != receipt.digest || receipt.generation != generation {
            return Err(Failure::Changed);
        }
        match receipt.state.as_str() {
            "delivered" => {
                self.0.remove(key);
                Ok(Frame::Delivered)
            }
            "unknown" => Ok(Frame::Pending),
            _ => Err(Failure::Invalid),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn awaiting_confirmation_preserves_request_and_cannot_send_again() {
        let mut book = Ledger::default();
        book.reserve("task", "grant", 7, b"line\r").unwrap();
        let response = |state: &str| InputReceipt {
            generation: "original".into(),
            digest: digest(b"line\r"),
            state: state.into(),
        };
        for _ in 0..4 {
            assert!(matches!(
                book.record("task", "grant", "original", response("unknown")),
                Ok(Frame::Pending)
            ));
            assert!(book.reserve("task", "grant", 8, b"line\r").is_err());
            assert_eq!(book.verify("task", "grant"), Ok(7));
        }
        assert!(book.verify("task", "new").is_err());
        assert!(
            book.record("task", "grant", "new", response("delivered"))
                .is_err()
        );
        let mut changed = response("delivered");
        changed.digest = digest(b"other");
        assert!(book.record("task", "grant", "original", changed).is_err());
        assert!(matches!(
            book.record("task", "grant", "original", response("delivered")),
            Ok(Frame::Delivered)
        ));
        assert_eq!(book.pending("task"), None);
    }
}
