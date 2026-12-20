//! Only configured references confirmed under the existing accessor identity.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserChoice {
    pub label: String,
    pub selected: BrowserOpen,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserChoices {
    pub version: u32,
    pub accessor: String,
    pub authority: String,
    pub configured: usize,
    pub unconfirmed: usize,
    pub choices: Vec<BrowserChoice>,
}
impl PeerHost {
    pub(super) async fn browser_choices(&self, authority: String) -> Result<BrowserChoices> {
        let parsed = authority.parse::<hyper::http::uri::Authority>()?;
        if authority.len() > 512
            || !authority.is_ascii()
            || authority.contains('@')
            || parsed.host().is_empty()
            || parsed.port_u16().is_none()
        {
            return error("invalid browser choice authority");
        }
        let port = parsed.port_u16().ok_or("missing port")?;
        let host = self.clone();
        let references = self
            .routing_blocking(move || host.browser_references())
            .await?;
        let mut result = BrowserChoices {
            version: 1,
            accessor: self.id.to_string(),
            authority,
            configured: references.len(),
            unconfirmed: 0,
            choices: vec![],
        };
        // Leave room inside the existing five-second management exchange for
        // headers and the bounded metadata response. No target TCP is dialled.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
        let mut seen = BTreeSet::new();
        for (label, exit, hint) in references {
            if exit.target.port() != port {
                continue;
            }
            if !seen.insert((
                exit.node.clone(),
                exit.resource.clone(),
                exit.generation.clone(),
            )) {
                continue;
            }
            if tokio::time::Instant::now() >= deadline {
                result.unconfirmed += 1;
                continue;
            }
            let future: Pin<
                Box<dyn std::future::Future<Output = Result<BrowserChoice>> + Send + '_>,
            > = Box::pin(async {
                let binding = self
                    .prepare_browser_exit(exit.clone(), hint.parse()?)
                    .await?;
                binding.current().await?;
                let scope = binding.origin_scope(&result.authority)?;
                Ok(BrowserChoice {
                    label,
                    selected: BrowserOpen {
                        exit,
                        hint,
                        authority: result.authority.clone(),
                        original_scope: Some(scope),
                    },
                })
            });
            let checked = tokio::time::timeout_at(deadline, future).await;
            let choice = match checked {
                Ok(Ok(choice)) => choice,
                _ => {
                    result.unconfirmed += 1;
                    continue;
                }
            };
            result.choices.push(choice);
        }
        Ok(result)
    }
}
