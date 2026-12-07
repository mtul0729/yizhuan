package com.yizhuan.mobile.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

data class YizhuanExtendedColors(
    val departureContainer: Color,
    val onDepartureContainer: Color,
    val departureAccent: Color,
    val arrivalContainer: Color,
    val onArrivalContainer: Color,
    val arrivalAccent: Color,
    val dateContainer: Color,
    val onDateContainer: Color,
    val dateAccent: Color,
    val parametersContainer: Color,
    val onParametersContainer: Color,
    val parametersAccent: Color,
)

private val LightExtendedColors = YizhuanExtendedColors(
    departureContainer = Color(0xFFE5F7F1),
    onDepartureContainer = Color(0xFF073A31),
    departureAccent = Color(0xFF176B5B),
    arrivalContainer = Color(0xFFE8F1FA),
    onArrivalContainer = Color(0xFF12344A),
    arrivalAccent = Color(0xFF2F6690),
    dateContainer = Color(0xFFFFF4DF),
    onDateContainer = Color(0xFF4A3500),
    dateAccent = Color(0xFF9A6700),
    parametersContainer = Color(0xFFF1EEF7),
    onParametersContainer = Color(0xFF322B45),
    parametersAccent = Color(0xFF65558F),
)

private val DarkExtendedColors = YizhuanExtendedColors(
    departureContainer = Color(0xFF0D2B25),
    onDepartureContainer = Color(0xFFC9F2E6),
    departureAccent = Color(0xFF8CD5C1),
    arrivalContainer = Color(0xFF102A3A),
    onArrivalContainer = Color(0xFFCDE5F5),
    arrivalAccent = Color(0xFF8CC8E8),
    dateContainer = Color(0xFF32270D),
    onDateContainer = Color(0xFFFFE2A8),
    dateAccent = Color(0xFFFFC85C),
    parametersContainer = Color(0xFF272236),
    onParametersContainer = Color(0xFFE5DDF7),
    parametersAccent = Color(0xFFC9B8F0),
)

val LocalYizhuanExtendedColors = staticCompositionLocalOf { LightExtendedColors }

private val LightColors = lightColorScheme(
    primary = Color(0xFF176B5B),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFA8F2DD),
    onPrimaryContainer = Color(0xFF002019),
    secondary = Color(0xFF4A635C),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFCCE8DF),
    onSecondaryContainer = Color(0xFF06201A),
    tertiary = Color(0xFF3D6373),
    onTertiary = Color.White,
    background = Color(0xFFF7FBF8),
    onBackground = Color(0xFF191C1B),
    surface = Color(0xFFFFFFFF),
    onSurface = Color(0xFF191C1B),
    surfaceVariant = Color(0xFFDCE5E0),
    onSurfaceVariant = Color(0xFF404944),
    error = Color(0xFFBA1A1A),
    onError = Color.White,
    errorContainer = Color(0xFFFFDAD6),
    onErrorContainer = Color(0xFF410002),
    outline = Color(0xFF707974),
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFF8CD5C1),
    onPrimary = Color(0xFF00382E),
    primaryContainer = Color(0xFF005143),
    onPrimaryContainer = Color(0xFFA8F2DD),
    secondary = Color(0xFFB1CCC4),
    onSecondary = Color(0xFF1C352F),
    secondaryContainer = Color(0xFF334B45),
    onSecondaryContainer = Color(0xFFCCE8DF),
    tertiary = Color(0xFFA5CCDF),
    onTertiary = Color(0xFF073543),
    background = Color(0xFF0F1513),
    onBackground = Color(0xFFDEE4E0),
    surface = Color(0xFF0F1513),
    onSurface = Color(0xFFDEE4E0),
    surfaceVariant = Color(0xFF3F4945),
    onSurfaceVariant = Color(0xFFBFC9C3),
    error = Color(0xFFFFB4AB),
    onError = Color(0xFF690005),
    errorContainer = Color(0xFF93000A),
    onErrorContainer = Color(0xFFFFDAD6),
    outline = Color(0xFF89938D),
)

@Composable
fun YizhuanTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(
        LocalYizhuanExtendedColors provides if (darkTheme) {
            DarkExtendedColors
        } else {
            LightExtendedColors
        },
    ) {
        MaterialTheme(
            colorScheme = if (darkTheme) DarkColors else LightColors,
            content = content,
        )
    }
}
