package com.yizhuan.mobile.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

private val LightColors = lightColorScheme(
    primary = Color(0xFF176B5B),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFA8F2DD),
    onPrimaryContainer = Color(0xFF002019),
    secondary = Color(0xFF4A635C),
    background = Color(0xFFF7FBF8),
    surface = Color(0xFFFFFFFF),
    surfaceVariant = Color(0xFFDCE5E0),
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFF8CD5C1),
    onPrimary = Color(0xFF00382E),
    primaryContainer = Color(0xFF005143),
    onPrimaryContainer = Color(0xFFA8F2DD),
    secondary = Color(0xFFB1CCC4),
    background = Color(0xFF0F1513),
    surface = Color(0xFF0F1513),
    surfaceVariant = Color(0xFF3F4945),
)

@Composable
fun YizhuanTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = if (isSystemInDarkTheme()) DarkColors else LightColors,
        content = content,
    )
}
