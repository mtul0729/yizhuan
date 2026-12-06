package com.yizhuan.mobile

import android.content.Context

object TlsInit {
    init {
        System.loadLibrary("train_ffi")
    }

    @JvmStatic
    external fun init(context: Context)
}
