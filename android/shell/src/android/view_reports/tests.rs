use super::*;
use crate::boundary::handlers::LaunchStatus;
use crate::status::report_to;
use crate::{Insets, RawViewFacts, ShellCrossing};
use jni::errors::Error;
use jni::objects::{JString, JValue};
use jni::{jni_sig, InitArgsBuilder, JavaVM};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

#[path = "../../../tests/jvm/jdk.rs"]
#[allow(unsafe_code)]
mod jdk;

const FAILURE: &str = "Restore the Android display surface.";

fn check_refusal(
    env: &mut Env<'_>,
    result: Result<()>,
    reason: &str,
) -> std::result::Result<(), String> {
    if !matches!(result, Err(Error::JavaException)) {
        return Err(format!("expected a Java refusal, got {result:?}"));
    }
    let thrown = env
        .exception_occurred()
        .expect("pending view report exception");
    env.exception_clear();
    let message = thrown.get_message(env).unwrap().try_to_string(env).unwrap();
    assert_eq!(message, reason);
    let class = env
        .get_object_class(&thrown)
        .unwrap()
        .get_name(env)
        .unwrap()
        .try_to_string(env)
        .unwrap();
    if class == "java.lang.IllegalStateException" {
        return Ok(());
    }
    Err(format!("{class}: {message}"))
}

fn check_status_reports(
    env: &mut Env<'_>,
    root_control: bool,
    deliver: impl FnOnce(&LaunchStatus),
) -> Result<std::result::Result<(), &'static str>> {
    let (report, target, control, _control_root, kept, strong) =
        env.with_local_frame(16, |env| -> Result<_> {
            let activity = env.new_object(
                jni_str!("dev/exact/shell/NativeStatusTarget"),
                jni_sig!("()V"),
                &[],
            )?;
            let control = env.new_object(jni_str!("java/lang/Object"), jni_sig!("()V"), &[])?;
            let control_root = root_control
                .then(|| env.new_global_ref(&control))
                .transpose()?;
            let control = env.new_weak_ref(control)?;
            let kept = env.new_object(jni_str!("java/lang/Object"), jni_sig!("()V"), &[])?;
            let strong = env.new_global_ref(&kept)?;
            let target = env.new_weak_ref(&activity)?;
            let report_target = env.new_local_ref(&activity)?;
            let report = report_to(env, report_target)?;
            deliver(&report);
            assert!(!env.exception_check());
            assert_eq!(
                env.get_field(&activity, jni_str!("count"), jni_sig!("I"))?
                    .i()?,
                2,
                "expected the readiness and failure callbacks"
            );
            for (index, expected) in [(0, None), (1, Some(FAILURE))] {
                let status = env.call_method(
                    &activity,
                    jni_str!("status"),
                    jni_sig!("(I)Ljava/lang/String;"),
                    &[JValue::Int(index)],
                )?;
                let status = JString::cast_local(env, status.l()?)?;
                let actual = if status.is_null() {
                    None
                } else {
                    Some(status.try_to_string(env)?)
                };
                assert_eq!(actual.as_deref(), expected, "status callback {index}");
            }
            Ok((
                report,
                target,
                control,
                control_root,
                env.new_weak_ref(kept)?,
                strong,
            ))
        })?;
    env.call_static_method(
        jni_str!("java/lang/System"),
        jni_str!("gc"),
        jni_sig!("()V"),
        &[],
    )?;
    if !control.is_garbage_collected(env)? {
        return Ok(Err("the collector did not collect the unretained control"));
    }
    assert!(
        target.is_garbage_collected(env)?,
        "the reporter retained its target"
    );
    assert!(
        !kept.is_garbage_collected(env)?,
        "the collector ignored a global reference"
    );
    drop(strong);
    report(Ok(()));
    assert!(!env.exception_check());
    Ok(Ok(()))
}

fn vm(classes: Option<&Path>) -> JavaVM {
    let mut args = InitArgsBuilder::new().option("-XX:+UseSerialGC");
    if let Some(classes) = classes {
        args = args.option(format!("-Djava.class.path={}", classes.display()));
    }
    JavaVM::with_libjvm(args.build().unwrap(), || {
        Ok(jdk::jdk_home().join(jdk::jvm_library()))
    })
    .unwrap()
}

#[cfg(target_os = "linux")]
pub(crate) fn failed_status_post(ready: impl FnOnce(), deliver: impl FnOnce(&LaunchStatus)) {
    vm(None)
        .attach_current_thread_for_scope(|env| -> Result<()> {
            let activity = env.new_object(jni_str!("java/lang/Object"), jni_sig!("()V"), &[])?;
            let report = report_to(env, activity)?;
            ready();
            deliver(&report);
            assert!(!env.exception_check());
            println!("the failed status post returned");
            Ok(())
        })
        .unwrap();
}

macro_rules! jvm_insets {
    ($name:ident, $handler:ident, ($($parameters:tt)*), ($($arguments:tt)*)) => {
        #[allow(non_snake_case)]
        fn $name<'local>(
            env: &mut Env<'local>,
            surface: &mut Surface<()>,
            $($parameters)*
        ) -> Result<()> {
            $handler(env, surface, $($arguments)*, 700)
        }
    };
}

insets_entry!(jvm_insets, nativeInsets, insets);

fn native_insets(
    env: &mut Env<'_>,
    surface: &mut Surface<()>,
    sides: [[i32; 4]; 4],
    density: f32,
) -> Result<()> {
    let mut rectangle = |sides: [i32; 4]| {
        env.new_object(
            jni_str!("android/graphics/Insets"),
            jni_sig!("(IIII)V"),
            &sides.map(JValue::Int),
        )
    };
    let [status, navigation, caption, cutout] = sides;
    let status = rectangle(status)?;
    let navigation = rectangle(navigation)?;
    let caption = rectangle(caption)?;
    let cutout = rectangle(cutout)?;
    nativeInsets(env, surface, status, navigation, caption, cutout, density)
}

fn check_rectangles(facts: RawViewFacts) -> std::result::Result<(), &'static str> {
    for (name, actual, expected) in [
        ("status", facts.status, Insets([1, 2, 3, 4])),
        ("navigation", facts.navigation, Insets([5, 6, 7, 8])),
        ("caption", facts.caption, Insets([9, 10, 11, 12])),
        ("cutout", facts.cutout, Insets([13, 14, 15, 16])),
    ] {
        if actual != expected {
            return Err(name);
        }
    }
    Ok(())
}

#[test]
fn jni_view_report_refusals_use_the_exception_caught_by_the_activity() {
    let (main, mut frame) = ShellCrossing::new().split();
    let mut surface = Surface::open(main, || (1, 1), Arc::new(|_| panic!()), |_| Ok(())).unwrap();
    surface.insets([[0; 4]; 4], 2.0, 2).unwrap();
    surface.created(1, Some(()), (2, 2));
    let classes = jdk::Scratch::new("native-status");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/jvm/dev/exact/shell/NativeStatusTarget.java");
    let output = Command::new(jdk::jdk_home().join("bin/javac"))
        .arg("-d")
        .arg(&classes.0)
        .arg(source)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/jvm/android/graphics/Insets.java"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let vm = vm(Some(&classes.0));
    vm.attach_current_thread_for_scope(|env| -> Result<()> {
        for _ in 0..2 {
            let result = changed(env, &mut surface, 1, 8193, 200, 2.0, 500);
            check_refusal(
                env,
                result,
                "Supply SurfaceHolder extents from 1 to 8192 pixels and a finite positive density that preserves the pixel extent and finite insets.",
            )
            .unwrap();
            let batch = frame.drain();
            assert!(batch.window.is_none() && batch.facts.is_none());
        }
        let deliver = |report: &LaunchStatus| {
            let report = report.clone();
            std::thread::spawn(move || {
                report(Ok(()));
                report(Err(FAILURE.into()));
            })
            .join()
            .unwrap();
        };
        check_status_reports(env, false, deliver)?.unwrap();
        assert_eq!(
            check_status_reports(env, true, deliver)?,
            Err("the collector did not collect the unretained control")
        );
        let result = changed(env, &mut surface, 1, 100, 200, 0.0, 500);
        check_refusal(
            env,
            result,
            "Supply SurfaceHolder extents from 1 to 8192 pixels and a finite positive density that preserves the pixel extent and finite insets.",
        ).unwrap();
        let stalled = frame.drain();
        assert!(stalled.window.is_none() && stalled.facts.is_none());
        let sides = [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12], [13, 14, 15, 16]];
        native_insets(env, &mut surface, sides, 2.0)?;
        let initial = frame.drain();
        let owner = initial.window.unwrap();
        let (id, previous) = initial.facts.unwrap();
        assert_eq!(id, owner.id());
        assert_eq!(previous.derive().unwrap().pixels, [100, 200]);
        assert_eq!(previous.density, 2.0);
        check_rectangles(previous).unwrap();

        let density_reason = "Supply a finite positive density that preserves the SurfaceHolder extent and finite insets.";
        let result = native_insets(env, &mut surface, sides, 0.0);
        check_refusal(env, result, density_reason).unwrap();
        let suppressed = native_insets(env, &mut surface, sides, 0.0).or_else(|_| {
            env.exception_clear();
            Ok(())
        });
        assert_eq!(
            check_refusal(env, suppressed, density_reason).unwrap_err(),
            "expected a Java refusal, got Ok(())"
        );
        assert!(frame.drain().facts.is_none());
        native_insets(env, &mut surface, sides, 3.0)?;
        let (id, corrected) = frame.drain().facts.unwrap();
        assert_eq!((id, corrected), (owner.id(), RawViewFacts { density: 3.0, ..previous }));

        // Seed the fields most likely to go unnoticed when their union is read.
        let mut swapped = sides;
        swapped.swap(1, 2);
        native_insets(env, &mut surface, swapped, 2.0)?;
        assert_eq!(check_rectangles(frame.drain().facts.unwrap().1), Err("navigation"));
        native_insets(env, &mut surface, sides, 2.0)?;
        assert_eq!(frame.drain().facts, Some((owner.id(), previous)));

        let extent_reason = "Supply nonnegative SurfaceHolder extents.";
        let result = changed(env, &mut surface, 1, -1, 200, 4.0, 500);
        check_refusal(env, result, extent_reason).unwrap();
        assert!(frame.drain().facts.is_none());
        let mut negative = sides;
        negative[0][0] = -1;
        let result = native_insets(env, &mut surface, negative, 4.0);
        check_refusal(env, result, "Supply nonnegative WindowInsets sides.").unwrap();
        assert!(frame.drain().facts.is_none());
        changed(env, &mut surface, 1, 101, 200, 2.0, 500)?;
        assert_eq!(
            frame.drain().facts,
            Some((
                owner.id(),
                RawViewFacts {
                    width_px: 101,
                    ..previous
                }
            )),
        );

        let wrong_class = env.throw((
            jni_str!("java/lang/IllegalArgumentException"),
            jni_str!("Supply nonnegative SurfaceHolder extents."),
        ));
        let failure = check_refusal(env, wrong_class, extent_reason).unwrap_err();
        assert_eq!(
            failure,
            format!("java.lang.IllegalArgumentException: {extent_reason}")
        );
        Ok(())
    })
    .unwrap();
}
