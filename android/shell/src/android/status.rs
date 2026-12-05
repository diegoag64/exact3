use crate::boundary::handlers::LaunchStatus;
use jni::errors::Result;
use jni::objects::{JObject, JValue};
use jni::{jni_sig, jni_str, Env};
use std::sync::Arc;

pub(crate) fn report_to(env: &Env<'_>, activity: JObject<'_>) -> Result<LaunchStatus> {
    let vm = env.get_java_vm()?;
    let activity = env.new_weak_ref(activity)?;
    Ok(Arc::new(move |result| {
        let _ = vm.attach_current_thread_for_scope(|env| -> Result<()> {
            let Some(activity) = activity.upgrade_local(env)? else {
                return Ok(());
            };
            let failure = match result {
                Ok(()) => JObject::null(),
                Err(reason) => env.new_string(reason)?.into(),
            };
            env.call_method(
                &activity,
                jni_str!("onNativeStatus"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&failure)],
            )?;
            Ok(())
        });
    }))
}
