use super::*;
use std::{
    path::PathBuf,
    sync::{atomic::AtomicUsize, mpsc},
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    path: PathBuf,
    dirs: Arc<AppDirectories>,
    grants: Arc<GrantSet>,
}

impl Fixture {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("exact-image-work-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        for root in ["data", "cache", "tmp"] {
            std::fs::create_dir_all(path.join(root)).unwrap();
        }
        std::fs::write(path.join("tmp/in"), b"new").unwrap();
        std::fs::write(path.join("data/out"), b"old").unwrap();
        let dirs = Arc::new(
            AppDirectories::new(path.join("data"), path.join("cache"), path.join("tmp")).unwrap(),
        );
        Self {
            path,
            dirs,
            grants: Arc::new(GrantSet::parse("fs.read app:/\nfs.write app:/").unwrap()),
        }
    }

    fn job(&self, work: &ImageWork, service: &ImageService) -> ImageJob {
        ImageJob::prepare(
            work,
            Some(service),
            Some(self.dirs.clone()),
            self.grants.clone(),
            "app:/tmp/in",
            "app:/data/out",
            ImageRequest {
                max_dimension: 16,
                max_bytes: Some(32),
                format: ImageFormat::Jpeg,
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn output(&self) -> Vec<u8> {
        std::fs::read(self.path.join("data/out")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct Codec<F>(F);

impl<F: Fn(&[u8], &WorkControl) -> Result<CompressedImage, FsError> + Send + Sync> ImageCodec
    for Codec<F>
{
    fn limits(&self) -> CodecLimits {
        CodecLimits {
            max_pixels: 1024,
            max_scratch_bytes: 1024,
        }
    }

    fn encode(
        &self,
        source: &[u8],
        _: ImageRequest,
        control: &WorkControl,
    ) -> Result<CompressedImage, FsError> {
        (self.0)(source, control)
    }
}

fn encoded(source: &[u8], _: &WorkControl) -> Result<CompressedImage, FsError> {
    Ok(CompressedImage {
        bytes: source.to_vec(),
        width: 2,
        height: 1,
        ..Default::default()
    })
}

fn service<
    F: Fn(&[u8], &WorkControl) -> Result<CompressedImage, FsError> + Send + Sync + 'static,
>(
    codec: F,
    limits: WorkLimits,
) -> ImageService {
    ImageService::new(Arc::new(Codec(codec)), limits).unwrap()
}

#[test]
fn oversized_source_reports_image_quota_before_the_codec_and_keeps_the_target() {
    let f = Fixture::new();
    std::fs::File::create(f.path.join("tmp/in"))
        .unwrap()
        .set_len(MAX_SOURCE_BYTES + 1)
        .unwrap();
    let limits = WorkLimits::default();
    let work = ImageWork::new(limits);
    let service = service(|_, _| panic!("over-quota input reached codec"), limits);
    let result = f.job(&work, &service).execute();
    assert_eq!(result, Err(failed("too-large: the source is over 64 MiB")));
    assert_eq!(f.output(), b"old");
    assert_eq!(work.outstanding_workers(), 0);
}

#[test]
fn provider_diagnostics_are_bounded_before_completion_retention() {
    let f = Fixture::new();
    let limits = WorkLimits::default();
    let work = ImageWork::new(limits);
    let codec = service(|_, _| Err(FsError::failed("😀".repeat(8192))), limits);
    let job = f.job(&work, &codec);
    let handle = job.handle();
    let error = job.execute().unwrap_err();
    assert!(error.to_string().len() <= MAX_ERROR_BYTES);
    assert!(
        handle
            .take_outcome()
            .unwrap()
            .unwrap_err()
            .to_string()
            .len()
            <= MAX_ERROR_BYTES
    );
    assert_eq!(f.output(), b"old");
}

#[test]
fn codec_and_publication_observer_panics_settle_and_release_workers() {
    let f = Fixture::new();
    let limits = WorkLimits::default();
    let work = ImageWork::new(limits);
    let codec = service(|_, _| panic!("codec panic fixture"), limits);
    let job = f.job(&work, &codec);
    let handle = job.handle();
    assert!(job.execute().is_err());
    assert_eq!(work.outstanding_workers(), 0);
    assert!(matches!(handle.cancel(), CancelResult::Settled(Err(_))));
    handle.take_outcome();

    let codec = service(encoded, limits);
    let job = f.job(&work, &codec);
    let handle = job.handle();
    assert!(job
        .execute_with_commit_observer(|_| panic!("observer panic fixture"))
        .is_err());
    assert_eq!(work.outstanding_workers(), 0);
    assert!(matches!(handle.cancel(), CancelResult::Settled(Err(_))));
    assert_eq!(f.output(), b"old");
    handle.take_outcome();
    assert_eq!(work.pending_completions(), 0);
}

#[test]
fn losing_cancel_is_immediate_and_preserves_real_publication_outcome() {
    let f = Fixture::new();
    let work = ImageWork::new(WorkLimits::default());
    let (handle, worker) = work.admit().unwrap();
    assert!(handle.start());
    let target = f.dirs.prepare_atomic(&f.grants, "app:/data/out").unwrap();
    assert!(handle.reserve_commit(Instant::now() + Duration::from_secs(10)));
    let (release, blocked) = mpsc::channel();
    let publishing = handle.clone();
    let thread = std::thread::spawn(move || {
        let _worker = worker;
        blocked.recv().unwrap();
        target.write(b"published").unwrap();
        publishing.settle(Ok(ImageFile {
            width: 1,
            height: 1,
            size: 9,
            ..Default::default()
        }))
    });
    assert_eq!(handle.cancel(), CancelResult::CommitStarted);
    assert_eq!(f.output(), b"old");
    release.send(()).unwrap();
    let actual = thread.join().unwrap();
    assert_eq!(f.output(), b"published");
    assert_eq!(handle.cancel(), CancelResult::Settled(actual.clone()));
    assert_eq!(handle.take_outcome(), Some(actual));
    assert_eq!(work.pending_completions(), 0);
}

#[test]
fn a_transform_passes_its_options_and_extends_an_extensionless_target() {
    struct Echo;
    impl ImageCodec for Echo {
        fn limits(&self) -> CodecLimits {
            CodecLimits {
                max_pixels: 1024,
                max_scratch_bytes: 1024,
            }
        }
        fn encode(
            &self,
            source: &[u8],
            request: ImageRequest,
            _: &WorkControl,
        ) -> Result<CompressedImage, FsError> {
            assert_eq!(request.options.as_deref(), Some(r#"{"rotate":90}"#));
            assert_eq!(request.max_dimension, WorkLimits::default().max_dimension);
            Ok(CompressedImage {
                bytes: source.to_vec(),
                width: 1,
                height: 2,
                report: Some(r#"{"hdr":false}"#.into()),
                extension: Some("jpg"),
            })
        }
    }
    let f = Fixture::new();
    let limits = WorkLimits::default();
    let work = ImageWork::new(limits);
    let service = ImageService::new(Arc::new(Echo), limits).unwrap();
    let transform = |to: &str| {
        ImageJob::prepare(
            &work,
            Some(&service),
            Some(f.dirs.clone()),
            f.grants.clone(),
            "app:/tmp/in",
            to,
            ImageRequest {
                options: Some(r#"{"rotate":90}"#.into()),
                transform: true,
                ..Default::default()
            },
        )
    };
    let file = transform("app:/data/edit").unwrap().execute().unwrap();
    assert_eq!(file.path.as_deref(), Some("app:/data/edit.jpg"));
    assert_eq!(file.report.as_deref(), Some(r#"{"hdr":false}"#));
    assert_eq!((file.width, file.height, file.size), (1, 2, 3));
    assert_eq!(std::fs::read(f.path.join("data/edit.jpg")).unwrap(), b"new");
    assert!(!f.path.join("data/edit").exists());
}

#[test]
fn destination_parent_is_pinned_before_codec_and_close_cancels_queued_work() {
    let f = Fixture::new();
    let limits = WorkLimits::default();
    let work = ImageWork::new(limits);
    let path = f.path.clone();
    let svc = service(
        move |source, control| {
            std::fs::rename(path.join("data"), path.join("saved")).unwrap();
            std::fs::create_dir(path.join("data")).unwrap();
            encoded(source, control)
        },
        limits,
    );
    f.job(&work, &svc).execute().unwrap();
    assert!(!f.path.join("data/out").exists());
    assert_eq!(std::fs::read(f.path.join("saved/out")).unwrap(), b"new");

    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let svc2 = service(
        move |s, c| {
            seen.fetch_add(1, Ordering::Relaxed);
            encoded(s, c)
        },
        limits,
    );
    let queued = f.job(&work, &svc2);
    let handle = queued.handle();
    work.close();
    assert_eq!(handle.state(), WorkState::Abandoned);
    assert!(queued.execute().is_err());
    assert_eq!(count.load(Ordering::Relaxed), 0);
}
