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
        let references: Vec<_> = references
            .into_iter()
            .filter(|(_, exit, _)| {
                exit.target.port() == port
                    && seen.insert((
                        exit.node.clone(),
                        exit.resource.clone(),
                        exit.generation.clone(),
                    ))
            })
            .collect();
        // Two probes leave capacity inside the four policy-check slots for
        // foreground work. Equal wave budgets let later entries run even if an
        // entire earlier wave is silent. All futures are owned here: cancelling
        // this request drops both probes, their connections and scoped drivers.
        let quantum = Duration::from_secs(4) / references.len().div_ceil(2).max(1) as u32;
        for wave in references.chunks(2) {
            let until = (tokio::time::Instant::now() + quantum).min(deadline);
            let (first, second) = tokio::join!(
                probe(self, &result.authority, wave.first(), until),
                probe(self, &result.authority, wave.get(1), until),
            );
            // Preserve configured order, independent of completion order.
            for checked in [first, second].into_iter().flatten() {
                match checked {
                    Ok(choice) => result.choices.push(choice),
                    Err(_) => result.unconfirmed += 1,
                }
            }
        }
        Ok(result)
    }
}

type Reference = (String, ExitInfo, String);
fn probe<'a>(
    host: &'a PeerHost,
    authority: &'a str,
    reference: Option<&'a Reference>,
    until: tokio::time::Instant,
) -> Pin<Box<dyn std::future::Future<Output = Option<Result<BrowserChoice>>> + Send + 'a>> {
    Box::pin(async move {
        let (label, exit, hint) = reference?;
        if tokio::time::Instant::now() >= until {
            return Some(error("browser choice unconfirmed"));
        }
        let preparing: Pin<
            Box<dyn std::future::Future<Output = Result<BrowserChoice>> + Send + '_>,
        > = Box::pin(async {
            let binding = host
                .prepare_browser_exit(exit.clone(), hint.parse()?)
                .await?;
            binding.current().await?;
            Ok(BrowserChoice {
                label: label.clone(),
                selected: BrowserOpen {
                    exit: exit.clone(),
                    hint: hint.clone(),
                    authority: authority.into(),
                    original_scope: Some(binding.origin_scope(authority)?),
                },
            })
        });
        Some(match tokio::time::timeout_at(until, preparing).await {
            Ok(result) => result,
            Err(_) => error("browser choice unconfirmed"),
        })
    })
}
