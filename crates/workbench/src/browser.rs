//! Browser intent and late-event guards. These values never grant network access.
use crate::routing::Target;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT_MOUNT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    Local,
    Borrowed { target: Target, scope: String },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Checking,
    Available,
    Unavailable,
    Revoked,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Loading,
    Ready,
    Blank,
    SiteError(u16),
    ProxyError,
    AccessDenied,
    Closed,
}
/// Correlation only: an executor must still validate its current authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Navigation {
    view: String,
    mount: u64,
    revision: u64,
    url: String,
    exit: Exit,
}
pub struct Page {
    view: String,
    mount: u64,
    revision: u64,
    intent_url: String,
    location: String,
    exit: Exit,
    network: Network,
    content: Content,
}

/// Backend-neutral browser surface used by a native renderer adapter.
///
/// The surface owns the current navigation ticket and delegates all late-event
/// checks to [`Page`].  A GPUI, mobile, or test renderer can use the same
/// contract without gaining any network or authority capability.
pub struct BrowserSurface {
    page: Page,
    navigation: Navigation,
}

impl BrowserSurface {
    pub fn open(view: String, url: String, exit: Exit) -> Option<Self> {
        let page = Page::new(view, url, exit)?;
        let navigation = page.navigation()?;
        Some(Self { page, navigation })
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn navigation(&self) -> &Navigation {
        &self.navigation
    }

    pub fn exit(&self) -> &Exit {
        self.page.exit()
    }

    pub fn observe_location(&mut self, url: String) -> bool {
        self.page.observe_location(&self.navigation, url)
    }

    pub fn observe_network(&mut self, network: Network) -> bool {
        self.page.observe_network(&self.navigation, network)
    }

    pub fn observe_content(&mut self, content: Content) -> bool {
        self.page.observe_content(&self.navigation, content)
    }

    pub fn navigate(&mut self, url: String, exit: Exit) -> bool {
        let Some(navigation) = self.page.navigate(url, exit) else {
            return false;
        };
        self.navigation = navigation;
        true
    }

    /// Rebind the current page to a freshly authorized exit without changing
    /// its committed URL.  This is the recovery operation for a lost borrowed
    /// route.  It creates a new navigation ticket so renderer events from the
    /// failed route cannot be accepted by the replacement route.
    pub fn reconnect(&mut self, exit: Exit) -> bool {
        self.navigate(self.page.url().into(), exit)
    }

    pub fn close(&mut self) {
        self.page.close();
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    fn borrowed(scope: &str) -> Exit {
        Exit::Borrowed {
            target: Target::new(
                "node".into(),
                "exit".into(),
                "connect".into(),
                "generation".into(),
            ),
            scope: scope.into(),
        }
    }

    #[test]
    fn surface_retires_old_renderer_events_after_retry() {
        let mut surface = BrowserSurface::open(
            "view".into(),
            "https://fixture/start".into(),
            borrowed("scope"),
        )
        .unwrap();
        let old = surface.navigation().clone();
        assert!(surface.observe_content(Content::Ready));
        assert!(surface.navigate(surface.page().url().into(), surface.exit().clone()));
        assert_ne!(&old, surface.navigation());
        assert!(!surface.page.observe_content(&old, Content::Blank));
        assert!(surface.observe_content(Content::Blank));
    }

    #[test]
    fn surface_reconnect_rebinds_scope_and_retires_old_ticket() {
        let mut surface = BrowserSurface::open(
            "view".into(),
            "https://fixture/start".into(),
            borrowed("old-scope"),
        )
        .unwrap();
        let old = surface.navigation().clone();
        assert!(surface.reconnect(borrowed("new-scope")));
        assert_eq!(surface.page().url(), "https://fixture/start");
        assert_eq!(surface.exit(), &borrowed("new-scope"));
        assert_ne!(&old, surface.navigation());
        assert!(!surface.page.observe_content(&old, Content::Ready));
        assert!(surface.observe_content(Content::Ready));
    }

    #[test]
    fn surface_close_rejects_late_transport_and_content_events() {
        let mut surface =
            BrowserSurface::open("view".into(), "http://fixture/".into(), Exit::Local).unwrap();
        surface.close();
        assert!(!surface.observe_network(Network::Unavailable));
        assert!(!surface.observe_content(Content::Ready));
        assert!(!surface.observe_location("http://fixture/late".into()));
    }
}
fn text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}
impl Page {
    /// URL parsing and authenticated exit selection belong to the Host adapter.
    pub fn new(view: String, url: String, exit: Exit) -> Option<Self> {
        if !text(&view, 128) || !text(&url, 8192) {
            return None;
        }
        // Keep the Rust 1.95 API; try_update is newer than the core MSRV.
        #[allow(deprecated)]
        let mount = NEXT_MOUNT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .ok()?;
        Some(Self {
            view,
            mount,
            revision: 1,
            location: url.clone(),
            intent_url: url,
            exit,
            network: Network::Checking,
            content: Content::Loading,
        })
    }
    pub fn url(&self) -> &str {
        &self.location
    }
    /// A current native navigation may report its committed redirect location;
    /// this changes no intent ticket, authority or network operation.
    pub fn observe_location(&mut self, navigation: &Navigation, url: String) -> bool {
        if !self.current(navigation) || !text(&url, 8192) {
            return false;
        }
        self.location = url;
        true
    }
    pub fn exit(&self) -> &Exit {
        &self.exit
    }
    pub fn network(&self) -> Network {
        self.network
    }
    pub fn content(&self) -> Content {
        self.content
    }
    pub fn navigation(&self) -> Option<Navigation> {
        (self.content != Content::Closed).then(|| Navigation {
            view: self.view.clone(),
            mount: self.mount,
            revision: self.revision,
            url: self.intent_url.clone(),
            exit: self.exit.clone(),
        })
    }
    /// Only an explicit user navigation/retry/exit change produces a new ticket.
    pub fn navigate(&mut self, url: String, exit: Exit) -> Option<Navigation> {
        if self.content == Content::Closed || !text(&url, 8192) {
            return None;
        }
        self.revision = self.revision.checked_add(1)?;
        self.location = url.clone();
        self.intent_url = url;
        self.exit = exit;
        self.network = Network::Checking;
        self.content = Content::Loading;
        self.navigation()
    }
    fn current(&self, navigation: &Navigation) -> bool {
        self.content != Content::Closed && self.navigation().as_ref() == Some(navigation)
    }
    /// Transport updates retain the URL and cannot initiate navigation or mark it loaded.
    pub fn observe_network(&mut self, navigation: &Navigation, network: Network) -> bool {
        if !self.current(navigation) || self.network == Network::Revoked {
            return false;
        }
        self.network = network;
        match network {
            Network::Revoked => self.content = Content::AccessDenied,
            Network::Unavailable => self.content = Content::ProxyError,
            _ => {}
        }
        true
    }
    /// Only native content observations may classify a completed load.
    pub fn observe_content(&mut self, navigation: &Navigation, content: Content) -> bool {
        if !self.current(navigation)
            || matches!(self.network, Network::Unavailable | Network::Revoked)
            || matches!(self.content, Content::ProxyError | Content::AccessDenied)
            || !matches!(
                content,
                Content::Ready | Content::Blank | Content::SiteError(400..=599)
            )
        {
            return false;
        }
        self.content = content;
        true
    }
    pub fn close(&mut self) {
        self.content = Content::Closed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn borrowed(scope: &str) -> Exit {
        Exit::Borrowed {
            target: Target::new(
                "c".into(),
                "exit".into(),
                "connect".into(),
                "generation".into(),
            ),
            scope: scope.into(),
        }
    }
    #[test]
    fn recovery_keeps_the_page_and_requires_explicit_retry() {
        let mut page = Page::new(
            "view".into(),
            "https://fixture/page".into(),
            borrowed("original"),
        )
        .unwrap();
        let original = page.navigation().unwrap();
        assert!(page.observe_content(&original, Content::Ready));
        assert!(page.observe_network(&original, Network::Unavailable));
        assert_eq!(page.content(), Content::ProxyError);
        assert!(!page.observe_content(&original, Content::Ready));
        assert!(page.observe_network(&original, Network::Available));
        assert_eq!(page.content(), Content::ProxyError);
        assert!(!page.observe_content(&original, Content::Ready));
        assert_eq!(page.url(), "https://fixture/page");
        assert_eq!(page.exit(), &borrowed("original"));
        let retry = page
            .navigate(page.url().into(), page.exit().clone())
            .unwrap();
        assert_ne!(original, retry);
        assert!(!page.observe_content(&original, Content::Ready));
        assert!(page.observe_content(&retry, Content::Ready));
    }
    #[test]
    fn exit_changes_revocation_and_close_reject_old_observations() {
        let mut page = Page::new("view".into(), "http://fixture/".into(), borrowed("old")).unwrap();
        let old = page.navigation().unwrap();
        assert!(page.observe_network(&old, Network::Revoked));
        assert!(!page.observe_network(&old, Network::Available));
        assert!(!page.observe_content(&old, Content::Ready));
        let fresh = page.navigate(page.url().into(), borrowed("new")).unwrap();
        assert!(!page.observe_content(&old, Content::Blank));
        assert!(page.observe_content(&fresh, Content::SiteError(503)));
        let local = page.navigate(page.url().into(), Exit::Local).unwrap();
        assert!(!page.observe_network(&fresh, Network::Unavailable));
        assert!(page.observe_content(&local, Content::Blank));
        page.close();
        assert!(page.navigation().is_none());
        assert!(!page.observe_content(&local, Content::Ready));
        assert!(
            page.navigate("http://fixture/".into(), Exit::Local)
                .is_none()
        );
    }
    #[test]
    fn reopening_the_same_named_view_cannot_accept_its_previous_mount() {
        let mut old = Page::new("same-view".into(), "http://fixture/".into(), Exit::Local).unwrap();
        let stale = old.navigation().unwrap();
        old.close();
        let mut reopened =
            Page::new("same-view".into(), "http://fixture/".into(), Exit::Local).unwrap();
        assert!(!reopened.observe_content(&stale, Content::Ready));
    }
    #[test]
    fn committed_location_preserves_ticket_and_stale_location_cannot_replace_retry() {
        let mut page = Page::new(
            "view".into(),
            "https://fixture/start".into(),
            borrowed("scope"),
        )
        .unwrap();
        let first = page.navigation().unwrap();
        assert!(page.observe_location(&first, "https://fixture/final".into()));
        assert_eq!(page.navigation(), Some(first.clone()));
        assert_eq!(page.url(), "https://fixture/final");
        assert!(page.observe_content(&first, Content::Ready));
        let retry = page
            .navigate(page.url().into(), page.exit().clone())
            .unwrap();
        assert!(!page.observe_location(&first, "https://fixture/stale".into()));
        assert_eq!(page.url(), "https://fixture/final");
        assert!(page.observe_content(&retry, Content::Blank));
        page.close();
        assert!(!page.observe_location(&retry, "https://fixture/closed".into()));
    }
}
