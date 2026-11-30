use super::*;

#[test]
fn bcp47_canonicalization_network_permission_and_download_cleanup_work() {
    let s = schema();
    s.validate().unwrap();
    assert!(s.slices[0].contributions.iter().any(|c| matches!(
        c,
        BundleContribution::AndroidPermission { name } if name == "android.permission.ACCESS_NETWORK_STATE"
    )));

    assert_eq!(canonicalize_bcp47("en_us").unwrap(), "en-US");
    assert_eq!(canonicalize_bcp47("zh_hant_tw").unwrap(), "zh-Hant-TW");

    let mut tr = TranslationSession::default();
    let (src, dst) = tr.begin_download(1, "en_us", "ja_jp").unwrap();
    assert_eq!((src.as_str(), dst.as_str()), ("en-US", "ja-JP"));
    assert_eq!(tr.active_download_count(), 1);
    assert!(tr.cancel(1));
    tr.destroy();
}

#[test]
fn seeded_refuses_bad_bcp47_and_same_source_target() {
    assert!(matches!(
        canonicalize_bcp47("123-bad"),
        Err(TranslationError::InvalidLanguageTag(_))
    ));
    let mut tr = TranslationSession::default();
    assert_eq!(
        tr.begin_download(1, "en-US", "en_us"),
        Err(TranslationError::SameSourceAndTarget("en-US".into()))
    );
}
