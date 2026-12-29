//! Invoke only the platform client and the fixed installed Khor stdio service.
use super::*;
const PROGRAM: &str = "/usr/bin/ssh";
const SERVICE: &str = "khor-peer ssh-carrier-stdio";
// These config-only counterparts were introduced together in OpenSSH 8.7.
// Older clients cannot enable the corresponding config behavior; we pass none
// of -f/-n/-N/-s. Recognized guards remain forced, never ignored or retried.
const COMPAT: &str = "IgnoreUnknown=ForkAfterAuthentication,StdinNull,SessionType";
const OPTIONS: &[&str] = &[
    "BatchMode=yes",
    "StrictHostKeyChecking=yes",
    "UpdateHostKeys=no",
    "ForwardAgent=no",
    "ForwardX11=no",
    "ClearAllForwardings=yes",
    "PermitLocalCommand=no",
    "ControlMaster=no",
    "ControlPath=none",
    "ControlPersist=no",
    "ForkAfterAuthentication=no",
    "StdinNull=no",
    "SessionType=default",
    "EscapeChar=none",
    "AddKeysToAgent=no",
];
fn arguments(destination: &str) -> Result<Vec<String>> {
    if destination.is_empty()
        || destination.len() > 255
        || destination.starts_with('-')
        || destination
            .bytes()
            .any(|byte| !byte.is_ascii_alphanumeric() && !b"_.@:-[]".contains(&byte))
        || destination.matches('@').count() > 1
        || destination.starts_with('@')
        || destination.ends_with('@')
    {
        return error("SSH carrier needs one explicit host alias");
    }
    let mut args = vec!["-o".to_owned(), COMPAT.to_owned(), "-T".to_owned()];
    for option in OPTIONS {
        args.extend(["-o".to_owned(), (*option).to_owned()]);
    }
    args.extend(["--".to_owned(), destination.to_owned(), SERVICE.to_owned()]);
    Ok(args)
}
impl PeerHost {
    /// One explicit attempt; no target enumeration, idle worker or redial.
    pub async fn terminal_over_ssh(
        &self,
        destination: &str,
        target: Target,
    ) -> Result<SshTerminal> {
        let started = Instant::now();
        let setup = started + REQUEST;
        let until = started + LIFETIME;
        let peer = target.validate()?;
        let args = arguments(destination)?;
        if peer == self.id {
            return error("SSH carrier cannot target itself");
        }
        tokio::time::timeout_at(setup.into(), self.authorize(peer)).await??;
        let store = self.store.clone();
        let slot = tokio::time::timeout_at(
            setup.into(),
            self.record_io(move || store.peer_relay_slot()),
        )
        .await??;
        let mut command = tokio::process::Command::new(PROGRAM);
        command.args(args);
        let (owned, reader, writer) = Owned::launch(command, slot)?;
        self.connect_ssh_owned(target, reader, writer, setup, until, owned)
            .await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_command_has_one_fixed_service_and_no_shell_or_forward_options() {
        let args = arguments("owner@controlled-host").unwrap();
        assert_eq!(PROGRAM, "/usr/bin/ssh");
        assert_eq!(&args[..2], ["-o", COMPAT]);
        let ignored = COMPAT
            .strip_prefix("IgnoreUnknown=")
            .unwrap()
            .split(',')
            .collect::<Vec<_>>();
        assert_eq!(
            ignored,
            ["ForkAfterAuthentication", "StdinNull", "SessionType"]
        );
        assert!(!COMPAT.contains('*'));
        for security in [
            "StrictHostKeyChecking",
            "BatchMode",
            "ForwardAgent",
            "UpdateHostKeys",
            "ClearAllForwardings",
            "HostKeyAlgorithms",
            "KexAlgorithms",
        ] {
            assert!(!ignored.contains(&security));
        }
        assert_eq!(
            &args[args.len() - 3..],
            ["--", "owner@controlled-host", SERVICE]
        );
        for required in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "UpdateHostKeys=no",
            "ControlPath=none",
            "ClearAllForwardings=yes",
            "ForkAfterAuthentication=no",
        ] {
            assert!(args.iter().any(|arg| arg == required));
        }
        assert!(!args.iter().any(|arg| matches!(
            arg.as_str(),
            "-L" | "-R"
                | "-D"
                | "-A"
                | "-W"
                | "-t"
                | "-J"
                | "-i"
                | "-F"
                | "-f"
                | "-n"
                | "-N"
                | "-s"
        )));
        assert!(arguments("[2001:db8::1]").is_ok());
        for rejected in [
            "",
            "-oProxyCommand=anything",
            "host other",
            "host;command",
            "host\ncommand",
            "ssh://host",
            "/tmp/host",
            "a@b@c",
            "host$(command)",
        ] {
            assert!(arguments(rejected).is_err(), "unsafe destination accepted");
        }
    }
}
