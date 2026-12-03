use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::path::Path;
use zeroize::Zeroizing;

pub fn account_at(directory: &Path, account: &str) -> String {
    let directory = directory
        .canonicalize()
        .unwrap_or_else(|_| directory.to_owned());
    format!(
        "{:x}/{account}",
        Sha256::digest(directory.as_os_str().as_encoded_bytes())
    )
}

pub fn read_secret(account: &str, limit: usize) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let bytes = platform::read(account)?;
    ensure!(
        bytes.as_ref().is_none_or(|bytes| bytes.len() <= limit),
        "Stored credential is too large"
    );
    Ok(bytes)
}

pub use platform::{delete_secret, store_secret};

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use anyhow::Context;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::{
        io::Write,
        process::{Command, Output, Stdio},
    };

    fn command(action: &str, account: &str) -> Command {
        let mut command = Command::new("secret-tool");
        command.arg(action);
        if action == "store" {
            command.arg("--label=Zibblu");
        }
        command.args(["application", "com.zibblu.desktop", "account", account]);
        command.stdin(Stdio::null()).stderr(Stdio::piped());
        command
    }

    fn available(output: &Output) -> Result<bool> {
        if output.status.code() == Some(1) && output.stderr.is_empty() {
            return Ok(false);
        }
        ensure!(
            output.status.success(),
            "Could not access the desktop keyring. Unlock it and try again."
        );
        Ok(true)
    }

    pub(super) fn read(account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let mut output = command("lookup", account)
            .output()
            .context("Could not open the desktop keyring")?;
        let encoded = Zeroizing::new(std::mem::take(&mut output.stdout));
        if !available(&output)? {
            return Ok(None);
        }
        let encoded = std::str::from_utf8(&encoded)?.trim_end();
        Ok(Some(Zeroizing::new(STANDARD.decode(encoded)?)))
    }

    pub fn store_secret(account: &str, bytes: &[u8]) -> Result<()> {
        let encoded = Zeroizing::new(STANDARD.encode(bytes));
        let mut child = command("store", account)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .context("Could not open the desktop keyring")?;
        let written = child
            .stdin
            .take()
            .context("Missing keyring input")?
            .write_all(encoded.as_bytes());
        let output = child.wait_with_output()?;
        ensure!(
            available(&output)?,
            "Could not save the credential in the desktop keyring"
        );
        Ok(written?)
    }

    pub fn delete_secret(account: &str) -> Result<()> {
        let output = command("clear", account)
            .output()
            .context("Could not open the desktop keyring")?;
        available(&output)?;
        Ok(())
    }
}

#[cfg(target_os = "android")]
mod platform {
    use super::*;
    use anyhow::Context;
    use jni::{
        JavaVM,
        objects::{JByteArray, JClass, JObject},
    };

    fn call(
        action: &str,
        account: &str,
        bytes: Option<&[u8]>,
    ) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let android = ndk_context::android_context();
        // Wry owns the process-wide VM and global Android context reference.
        let vm = unsafe { JavaVM::from_raw(android.vm().cast()) }?;
        let context = unsafe { JObject::from_raw(android.context().cast()) };
        let mut env = vm.attach_current_thread()?;
        let result = env.with_local_frame(12, |env| -> jni::errors::Result<_> {
            let loader = env
                .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
                .l()?;
            let name = env.new_string("com.zibblu.android.ZibbluCredentials")?;
            let class = env
                .call_method(
                    loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[(&name).into()],
                )?
                .l()?;
            let operation = env.new_string(action)?;
            let account = env.new_string(account)?;
            let data = match bytes {
                Some(bytes) => env.byte_array_from_slice(bytes)?,
                None => JByteArray::from(JObject::null()),
            };
            let result = env
                .call_static_method(
                    JClass::from(class),
                    "access",
                    "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;[B)[B",
                    &[
                        (&context).into(),
                        (&operation).into(),
                        (&account).into(),
                        (&data).into(),
                    ],
                )?
                .l()?;
            if result.is_null() {
                return Ok(None);
            }
            let data = JByteArray::from(result);
            let bytes = env.convert_byte_array(&data)?;
            env.set_byte_array_region(&data, 0, &vec![0; bytes.len()])?;
            Ok(Some(Zeroizing::new(bytes)))
        });
        if env.exception_check()? {
            env.exception_clear()?;
        }
        result.context("Could not access the Android credential store")
    }

    pub(super) fn read(account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        call("read", account, None)
    }

    pub fn store_secret(account: &str, bytes: &[u8]) -> Result<()> {
        call("write", account, Some(bytes))?;
        Ok(())
    }

    pub fn delete_secret(account: &str) -> Result<()> {
        call("delete", account, None)?;
        Ok(())
    }
}
