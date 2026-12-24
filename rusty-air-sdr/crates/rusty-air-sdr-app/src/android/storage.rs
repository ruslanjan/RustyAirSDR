// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The user's files on Android: the calls to `MainActivity` for the folder
//! `Download/RustyAirSDR` and for the file manager. See `crate::filedlg`.

use super::usb::with_env;
use crate::filedlg::Ask;
use jni::objects::{JString, JValue};
use jni::{jni_sig, jni_str};
use std::path::{Path, PathBuf};

/// `activity.sharedDir(ask, button)`: the folder `Download/RustyAirSDR`. The error is
/// the reason for the user: the app may not write there yet (Android 10 and
/// earlier need a permission; `ask` can show Android's dialog for it), or the
/// folder cannot be made.
pub(crate) fn shared_dir(ask: Ask) -> Result<PathBuf, &'static str> {
    const NOT_MADE: &str = "The folder Download/RustyAirSDR cannot be used on this phone.";
    let answer = with_env(|env, activity| {
        let o = env.call_method(activity, jni_str!("sharedDir"), jni_sig!("(ZZ)Ljava/lang/String;"), &[JValue::Bool(ask != Ask::No), JValue::Bool(ask == Ask::Button)])?.l()?;
        if o.is_null() {
            return Ok(None);
        }
        // SAFETY: the method returns a java.lang.String.
        let s = unsafe { JString::from_raw(env, o.into_raw()) };
        s.try_to_string(env).map(Some)
    });
    match answer {
        Ok(Some(d)) if !d.is_empty() => Ok(PathBuf::from(d)),
        Ok(Some(_)) => Err(NOT_MADE),
        Ok(None) => Err("To save in Download/RustyAirSDR, allow the storage access: in Android's dialog, or in the phone's Settings > Apps > RustyAirSDR > Permissions."),
        Err(e) => {
            log::warn!("shared folder: {e}");
            Err(NOT_MADE)
        }
    }
}

/// `activity.openFolder(path)`: shows the folder in the file manager.
pub(crate) fn open_folder(p: &Path) -> Result<(), String> {
    let text = p.to_string_lossy();
    let opened = with_env(|env, activity| {
        let s = env.new_string(&*text)?;
        env.call_method(activity, jni_str!("openFolder"), jni_sig!("(Ljava/lang/String;)Z"), &[JValue::Object(&s)])?.z()
    })?;
    if opened { Ok(()) } else { Err("no file manager opened the folder".to_owned()) }
}
