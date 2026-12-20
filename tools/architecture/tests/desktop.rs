//! One GPUI source and explicit immutable transitive forks for future Zed embedding.
use cargo_metadata::{CargoOpt, MetadataCommand};
#[test]
fn desktop_uses_one_reviewed_gpui_source() {
    let graph = MetadataCommand::new()
        .manifest_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"))
        .features(CargoOpt::AllFeatures)
        .other_options(vec!["--locked".into()])
        .exec()
        .unwrap();
    let allowed = [
        "git+https://github.com/zed-industries/gpui?rev=72729192efec27c9f1072f5fba3c272dc38ee2fa#72729192efec27c9f1072f5fba3c272dc38ee2fa",
        "git+https://github.com/zed-industries/font-kit?rev=94b0f28166665e8fd2f53ff6d268a14955c82269#94b0f28166665e8fd2f53ff6d268a14955c82269",
        "git+https://github.com/zed-industries/scap?rev=b5c86ec58dd4b6b7732bf6ac8be03d6b1f190a82#b5c86ec58dd4b6b7732bf6ac8be03d6b1f190a82",
        "git+https://github.com/zed-industries/alacritty?rev=4c129667ce56611becdc82de6e28218c80e2e88f#4c129667ce56611becdc82de6e28218c80e2e88f",
    ];
    assert_eq!(
        graph.packages.iter().filter(|p| p.name == "gpui").count(),
        1
    );
    assert_eq!(
        graph
            .packages
            .iter()
            .filter(|p| p.name == "gpui_platform")
            .count(),
        1
    );
    for package in &graph.packages {
        if let Some(source) = &package.source
            && source.repr.starts_with("git+")
        {
            assert!(
                allowed.contains(&source.repr.as_str()),
                "unreviewed source {}",
                source.repr
            );
        }
        if package.name.starts_with("gpui") {
            assert_eq!(
                package.source.as_ref().map(|source| source.repr.as_str()),
                Some(allowed[0]),
                "GPUI cannot be patched to a different or local source"
            );
        }
    }
}
