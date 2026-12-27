//! Thread priority, so that a search on every core leaves the window responsive.

/// Makes the current thread give way to threads of normal priority. Failure changes nothing.
pub fn lower_current_thread() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        extern "C" {
            fn nice(increment: i32) -> i32;
        }
        // On Linux this changes the calling thread only, not the whole program.
        unsafe { nice(10) };
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
        }
        const QOS_CLASS_UTILITY: u32 = 0x11;
        unsafe { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0) };
    }
}
