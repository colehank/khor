//! Use the same authenticated routing server that serves browser traffic.
//! No private owner paths cross this interface.
use super::Lab;
use khor_host::peer::routing::{
    RoutingClient, ZED_WORKSPACE_VERSION, ZedWorkspaceDiff, ZedWorkspaceOpen, ZedWorkspaceRelease,
    ZedWorkspaceSave,
};
use std::{fs, process::Command};

async fn connect(lab: &Lab) -> RoutingClient {
    lab.a
        .routing_connect_address(
            &lab.ae,
            lab.c.id(),
            lab.ce.addresses()[0].to_string().parse().unwrap(),
        )
        .await
        .unwrap()
}

async fn setup(child: bool) -> (Lab, RoutingClient, ZedWorkspaceOpen) {
    let lab = Lab::new().await;
    let repository = lab._root.path().join("repository");
    fs::create_dir(&repository).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&repository)
            .status()
            .unwrap()
            .success()
    );
    fs::write(repository.join("one"), "one").unwrap();
    fs::write(repository.join("two"), "one").unwrap();
    let source = if child {
        let child = repository.join("child");
        fs::create_dir(&child).unwrap();
        fs::write(child.join("one"), "child").unwrap();
        child
    } else {
        repository
    };
    let client = connect(&lab).await;
    let generation = lab.c.register_zed_workspace("scope", &source).unwrap();
    lab.c
        .grant_zed_workspace("scope", lab.a.id(), 60_000)
        .unwrap();
    let request = ZedWorkspaceOpen {
        version: ZED_WORKSPACE_VERSION,
        node: lab.c.id().to_string(),
        resource: "scope/one".into(),
        generation,
        writable: true,
    };
    (lab, client, request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selected_subdirectory_is_the_root() {
    let (lab, client, mut request) = setup(true).await;
    let opened = client.zed_open(request.clone()).await.unwrap();
    assert_eq!(opened.content, "child");
    request.resource = "scope/two".into();
    assert!(client.zed_open(request).await.is_err());
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_revision_sibling_cannot_borrow_a_file_lease() {
    let (lab, client, request) = setup(false).await;
    let doc = client.zed_open(request).await.unwrap();
    let sibling = "scope/two".to_owned();
    let diff = ZedWorkspaceDiff {
        version: doc.version,
        node: doc.node.clone(),
        resource: sibling.clone(),
        generation: doc.generation.clone(),
        lease: doc.lease.clone(),
    };
    assert!(client.zed_diff(diff).await.is_err());
    assert!(
        client
            .zed_save(ZedWorkspaceSave {
                version: doc.version,
                node: doc.node.clone(),
                resource: sibling.clone(),
                generation: doc.generation.clone(),
                lease: doc.lease.clone(),
                expected_revision: doc.revision,
                content: "forbidden".into(),
            })
            .await
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(lab._root.path().join("repository/two")).unwrap(),
        "one"
    );
    let mut release = ZedWorkspaceRelease {
        version: doc.version,
        node: doc.node,
        resource: sibling,
        generation: doc.generation,
        lease: doc.lease,
    };
    assert!(client.zed_release(release.clone()).await.is_err());
    release.resource = doc.resource;
    client.zed_release(release.clone()).await.unwrap();
    assert!(client.zed_release(release).await.is_err());
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_a_workspace_grant_invalidates_old_leases() {
    let (lab, client, request) = setup(false).await;
    let doc = client.zed_open(request.clone()).await.unwrap();
    // Another administrator can replace a grant between two remote RPCs.
    lab.c
        .grant_resource("workspace", "scope", lab.a.id(), 60_000)
        .unwrap();
    assert!(
        client
            .zed_diff(ZedWorkspaceDiff {
                version: doc.version,
                node: doc.node,
                resource: doc.resource,
                generation: doc.generation,
                lease: doc.lease,
            })
            .await
            .is_err()
    );
    client.zed_open(request).await.unwrap();
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_again_does_not_restore_workspace_authority() {
    let (lab, client, request) = setup(false).await;
    client.zed_open(request.clone()).await.unwrap();
    drop(client);
    lab.c.set_pair(lab.a.id(), false).unwrap();
    lab.c.set_pair(lab.a.id(), true).unwrap();
    let client = connect(&lab).await;
    assert!(client.zed_open(request.clone()).await.is_err());
    lab.c
        .grant_zed_workspace("scope", lab.a.id(), 60_000)
        .unwrap();
    client.zed_open(request).await.unwrap();
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_opening_connection_can_use_a_lease() {
    let (lab, first, request) = setup(false).await;
    let doc = first.zed_open(request.clone()).await.unwrap();
    let second = connect(&lab).await;
    let diff = ZedWorkspaceDiff {
        version: doc.version,
        node: doc.node,
        resource: doc.resource,
        generation: doc.generation,
        lease: doc.lease,
    };
    assert!(second.zed_diff(diff.clone()).await.is_err());
    first.zed_diff(diff.clone()).await.unwrap();
    drop(first);
    assert!(second.zed_diff(diff).await.is_err());
    second.zed_open(request).await.unwrap();
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_adapter_preserves_drafts_and_diffs_only_the_executor_file() {
    use khor_host::peer::routing::RoutingZedWorkspace;
    use khor_workbench::{
        editor::{BufferState, DocumentTarget, RemoteUpdate},
        zed::AsyncZedAdapter,
    };
    let (lab, client, request) = setup(false).await;
    let repository = lab._root.path().join("repository");
    let file = repository.join("one");
    assert!(
        Command::new("git")
            .args(["add", "one"])
            .current_dir(&repository)
            .status()
            .unwrap()
            .success()
    );
    let target = DocumentTarget::new(request.node, request.resource, request.generation).unwrap();
    let mut view = AsyncZedAdapter::open(RoutingZedWorkspace::new(client), target, true)
        .await
        .unwrap();
    view.edit("draft\n".into()).unwrap();
    fs::write(&file, "changed elsewhere").unwrap();
    assert!(view.save().await.is_err());
    assert_eq!(view.refresh().await.unwrap(), RemoteUpdate::Conflict);
    assert_eq!(view.buffer().content(), "draft\n");
    assert_eq!(
        view.buffer().conflict().unwrap().content,
        "changed elsewhere"
    );
    view.keep_local().unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "changed elsewhere");
    fs::write(&file, "second edit").unwrap();
    assert!(view.save().await.is_err());
    assert_eq!(view.refresh().await.unwrap(), RemoteUpdate::Conflict);
    view.accept_remote().unwrap();
    assert_eq!(view.buffer().content(), "second edit");
    view.edit("confirmed\n".into()).unwrap();
    view.save().await.unwrap();
    assert_eq!(view.buffer().state(), BufferState::Clean);
    assert_eq!(fs::read_to_string(&file).unwrap(), "confirmed\n");
    let diff = Command::new("git")
        .args(["diff", "--", "one"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(diff.status.success());
    assert_eq!(view.diff().await.unwrap().as_bytes(), diff.stdout);
    view.close().await.unwrap();
    view.close().await.unwrap();
    assert_eq!(view.buffer().state(), BufferState::Closed);
    assert!(view.diff().await.is_err());
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_editor_checks_the_same_lease_without_reopening_or_renewing_it() {
    use khor_host::peer::routing::RoutingZedWorkspace;
    use khor_workbench::{editor::DocumentTarget, zed::AsyncZedAdapter};
    let (lab, client, request) = setup(false).await;
    let target = DocumentTarget::new(request.node, request.resource, request.generation).unwrap();
    let mut view = AsyncZedAdapter::open(RoutingZedWorkspace::new(client), target, true)
        .await
        .unwrap();
    view.edit("draft".into()).unwrap();
    view.check_lease().await.unwrap();
    assert_eq!(view.buffer().content(), "draft");
    lab.c
        .revoke_zed_workspace("scope", Some(lab.a.id()))
        .unwrap();
    lab.c
        .grant_zed_workspace("scope", lab.a.id(), 60_000)
        .unwrap();
    assert!(view.check_lease().await.is_err());
    assert!(view.save().await.is_err());
    assert_eq!(
        fs::read_to_string(lab._root.path().join("repository/one")).unwrap(),
        "one"
    );
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorized_editor_can_discover_the_exact_workspace_generation() {
    let (lab, _route, request) = setup(false).await;
    let catalog = lab
        .a
        .connect(&lab.ae, lab.c.id(), lab.ce.addresses()[0])
        .await
        .unwrap();
    let visible = catalog.catalog().await.unwrap();
    assert!(visible.sources_confirmed);
    let matches: Vec<_> = visible
        .entries
        .iter()
        .filter(|e| e.kind == "workspace")
        .collect();
    assert_eq!(matches.len(), 1);
    let entry = matches[0];
    assert_eq!(entry.node, request.node);
    assert_eq!(entry.resource, "scope");
    assert_eq!(entry.capability, "edit");
    assert_eq!(entry.generation, request.generation);
    assert_eq!(entry.availability, "available");
    assert_eq!(entry.evidence.as_deref(), Some("workspace_present"));
    lab.c
        .revoke_zed_workspace("scope", Some(lab.a.id()))
        .unwrap();
    assert!(
        catalog
            .catalog()
            .await
            .unwrap()
            .entries
            .iter()
            .all(|e| e.kind != "workspace")
    );
    catalog.close();
    lab.close().await;
}
