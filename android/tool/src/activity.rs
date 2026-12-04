use crate::build::io;
use crate::sdk::{run, Sdk};
use crate::{Product, Result, MIN_SDK, TARGET_SDK};
use std::{fs, path::Path};

pub(crate) fn compile_activity(sdk: &Sdk, stage: &Path, product: Product) -> Result<()> {
    let package = product.package();
    let (label, body) = match product {
        Product::Hello => ("Hello", r#"System.loadLibrary("hello_android");"#),
        Product::Reference => (
            "Reference",
            r#"android.widget.TextView text = new android.widget.TextView(this);
        text.setText("Hello world");
        setContentView(text);"#,
        ),
    };
    let manifest = format!(
        r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{package}" android:versionCode="1" android:versionName="1">
    <uses-sdk android:minSdkVersion="{MIN_SDK}" android:targetSdkVersion="{TARGET_SDK}" />
    <application android:label="@string/app_name" android:extractNativeLibs="false">
        <activity android:name=".MainActivity" android:exported="true">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#
    );
    let activity = format!(
        "package {package};
public final class MainActivity extends android.app.Activity {{
    @Override public void onCreate(android.os.Bundle state) {{
        super.onCreate(state);
        {body}
    }}
}}
"
    );
    io(
        fs::create_dir_all(stage.join("res/values")),
        "create Android resources directory",
    )?;
    io(
        fs::write(
            stage.join("res/values/strings.xml"),
            format!(
                r#"<resources><string name="app_name">{label}</string></resources>
"#
            ),
        ),
        "write Android string resources",
    )?;
    io(
        fs::write(stage.join("AndroidManifest.xml"), manifest),
        "write Android manifest",
    )?;
    io(
        fs::write(stage.join("MainActivity.java"), activity),
        "write Android Activity",
    )?;
    run(
        sdk.command(&sdk.aapt2).current_dir(stage).args([
            "compile",
            "--dir",
            "res",
            "-o",
            "resources.zip",
        ]),
        "compile Android resources",
    )?;
    run(
        sdk.command(&sdk.aapt2)
            .current_dir(stage)
            .args(["link", "-I"])
            .arg(&sdk.jar)
            .args([
                "--manifest",
                "AndroidManifest.xml",
                "-o",
                "unsigned.apk",
                "resources.zip",
            ]),
        "link Android resources and manifest",
    )?;
    run(
        sdk.command(&sdk.javac)
            .current_dir(stage)
            .args(["--release", "8", "-classpath"])
            .arg(&sdk.jar)
            .arg("MainActivity.java"),
        "compile the Java Activity",
    )?;
    run(
        sdk.command(&sdk.d8)
            .current_dir(stage)
            .args(["--release", "--min-api", &MIN_SDK.to_string(), "--lib"])
            .arg(&sdk.jar)
            .args(["--output", ".", "MainActivity.class"]),
        "compile classes.dex",
    )?;
    Ok(())
}
