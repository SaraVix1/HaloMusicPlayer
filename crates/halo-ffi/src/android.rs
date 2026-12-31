//! What must be set up before anything else on Android.

use std::ffi::{c_char, c_int, CString};
use std::io::{BufRead, BufReader};
use std::os::fd::FromRawFd;

use jni::objects::{JClass, JObject};
use jni::JNIEnv;

#[link(name = "log")]
extern "C" {
    fn __android_log_write(level: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

const WARN: c_int = 5;

/// `com.saravix.halo.Native.init(context)`: cpal reaches Android's audio
/// classes through this context. Called once, before `Halo` is made.
#[no_mangle]
pub extern "system" fn Java_com_saravix_halo_Native_init(env: JNIEnv, _class: JClass, context: JObject) {
    let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(context)) else { return };
    // SAFETY: both pointers stay valid for the life of the process: the VM
    // always does, and the global reference is never released.
    unsafe {
        ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), context.as_obj().as_raw().cast());
    }
    std::mem::forget(context);
    errors_to_log();
}

/// Android throws stderr away; the backend reports there. To logcat, as "halo".
fn errors_to_log() {
    let mut ends = [0; 2];
    // SAFETY: plain calls on descriptors made here; the reading end is owned
    // by the thread below from then on.
    let read = unsafe {
        if libc::pipe(ends.as_mut_ptr()) != 0 || libc::dup2(ends[1], libc::STDERR_FILENO) < 0 {
            return;
        }
        libc::close(ends[1]);
        std::fs::File::from_raw_fd(ends[0])
    };
    let _ = std::thread::Builder::new().name("halo-log".into()).spawn(move || {
        for line in BufReader::new(read).split(b'\n').map_while(Result::ok) {
            if let Ok(text) = CString::new(line) {
                // SAFETY: both strings end in NUL and outlive the call.
                unsafe { __android_log_write(WARN, c"halo".as_ptr(), text.as_ptr()) };
            }
        }
    });
}
