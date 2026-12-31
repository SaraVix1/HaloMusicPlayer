package com.saravix.halo

import android.content.Context

/** Hands Rust the app's context, which its audio output needs. */
object Native {
    init { System.loadLibrary("halo_ffi") }

    @JvmStatic external fun init(context: Context)
}
