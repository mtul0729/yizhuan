package com.yizhuan.mobile

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.yizhuan.mobile.ui.YizhuanApp
import com.yizhuan.mobile.ui.theme.YizhuanTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        TlsInit.init(applicationContext)
        enableEdgeToEdge()
        setContent {
            YizhuanTheme {
                YizhuanApp()
            }
        }
    }
}
