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
