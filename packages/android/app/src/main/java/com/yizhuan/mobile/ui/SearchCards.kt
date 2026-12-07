package com.yizhuan.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.ui.theme.LocalYizhuanExtendedColors

internal enum class StationDirection {
    Origin,
    Destination,
}

internal enum class FeatureGlyph {
    Departure,
    Arrival,
    Date,
    Parameters,
}

internal data class FeatureTone(
    val container: Color,
    val content: Color,
    val accent: Color,
)

@Composable
internal fun stationTone(direction: StationDirection): FeatureTone {
    val colors = LocalYizhuanExtendedColors.current
    return when (direction) {
        StationDirection.Origin -> FeatureTone(
            container = colors.departureContainer,
            content = colors.onDepartureContainer,
            accent = colors.departureAccent,
        )

        StationDirection.Destination -> FeatureTone(
            container = colors.arrivalContainer,
            content = colors.onArrivalContainer,
            accent = colors.arrivalAccent,
        )
    }
}

@Composable
internal fun dateTone(): FeatureTone {
    val colors = LocalYizhuanExtendedColors.current
    return FeatureTone(
        container = colors.dateContainer,
        content = colors.onDateContainer,
        accent = colors.dateAccent,
    )
}

@Composable
internal fun parametersTone(): FeatureTone {
    val colors = LocalYizhuanExtendedColors.current
    return FeatureTone(
        container = colors.parametersContainer,
        content = colors.onParametersContainer,
        accent = colors.parametersAccent,
    )
}

@Composable
internal fun FeatureCard(
    tone: FeatureTone,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    OutlinedCard(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(22.dp),
        colors = CardDefaults.outlinedCardColors(containerColor = tone.container),
        border = BorderStroke(1.dp, tone.accent.copy(alpha = 0.24f)),
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            content = content,
        )
    }
}

@Composable
internal fun FeatureHeader(
    glyph: FeatureGlyph,
    tone: FeatureTone,
    title: String,
    subtitle: String? = null,
    subtitleColor: Color = tone.content.copy(alpha = 0.72f),
    trailing: @Composable () -> Unit = {},
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        FeatureIconBadge(glyph = glyph, tone = tone)
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = tone.accent,
            )
            if (subtitle != null) {
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodySmall,
                    color = subtitleColor,
                )
            }
        }
        trailing()
    }
}

@Composable
internal fun FeatureBadge(text: String, tone: FeatureTone) {
    Surface(
        shape = CircleShape,
        color = tone.accent.copy(alpha = 0.14f),
        contentColor = tone.accent,
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelSmall,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
        )
    }
}

@Composable
private fun FeatureIconBadge(glyph: FeatureGlyph, tone: FeatureTone) {
    Surface(
        modifier = Modifier.size(42.dp),
        shape = RoundedCornerShape(13.dp),
        color = tone.accent.copy(alpha = 0.14f),
        contentColor = tone.accent,
    ) {
        Box(contentAlignment = Alignment.Center) {
            FeatureGlyphIcon(
                glyph = glyph,
                modifier = Modifier.size(22.dp),
            )
        }
    }
}

@Composable
private fun FeatureGlyphIcon(glyph: FeatureGlyph, modifier: Modifier = Modifier) {
    val color = LocalContentColor.current
    Canvas(modifier) {
        val stroke = size.minDimension * 0.12f
        val pad = size.minDimension * 0.16f
        when (glyph) {
            FeatureGlyph.Departure -> drawArrow(
                start = Offset(pad, size.height - pad),
                end = Offset(size.width - pad, pad),
                color = color,
                stroke = stroke,
            )

            FeatureGlyph.Arrival -> drawArrow(
                start = Offset(pad, pad),
                end = Offset(size.width - pad, size.height - pad),
                color = color,
                stroke = stroke,
            )

            FeatureGlyph.Date -> {
                val radius = CornerRadius(2.5.dp.toPx())
                drawRoundRect(
                    color = color,
                    topLeft = Offset(pad, pad * 1.25f),
                    size = Size(
                        width = size.width - pad * 2,
                        height = size.height - pad * 2.1f,
                    ),
                    cornerRadius = radius,
                    style = Stroke(width = stroke),
                )
                drawLine(
                    color = color,
                    start = Offset(pad, pad * 2.25f),
                    end = Offset(size.width - pad, pad * 2.25f),
                    strokeWidth = stroke,
                    cap = StrokeCap.Round,
                )
                drawCircle(
                    color = color,
                    radius = stroke * 0.7f,
                    center = Offset(size.width * 0.34f, size.height * 0.62f),
                )
                drawCircle(
                    color = color,
                    radius = stroke * 0.7f,
                    center = Offset(size.width * 0.66f, size.height * 0.62f),
                )
            }

            FeatureGlyph.Parameters -> {
                val rows = listOf(0.30f to 0.34f, 0.50f to 0.68f, 0.70f to 0.46f)
                rows.forEach { (y, knob) ->
                    drawLine(
                        color = color,
                        start = Offset(pad, size.height * y),
                        end = Offset(size.width - pad, size.height * y),
                        strokeWidth = stroke,
                        cap = StrokeCap.Round,
                    )
                    drawCircle(
                        color = color,
                        radius = stroke * 1.15f,
                        center = Offset(size.width * knob, size.height * y),
                    )
                }
            }
        }
    }
}

private fun DrawScope.drawArrow(
    start: Offset,
    end: Offset,
    color: Color,
    stroke: Float,
) {
    drawLine(
        color = color,
        start = start,
        end = end,
        strokeWidth = stroke,
        cap = StrokeCap.Round,
    )
    val head = stroke * 1.8f
    val horizontal = if (end.x >= start.x) -head else head
    val vertical = if (end.y >= start.y) -head else head
    drawLine(
        color = color,
        start = end,
        end = Offset(end.x + horizontal, end.y),
        strokeWidth = stroke,
        cap = StrokeCap.Round,
    )
    drawLine(
        color = color,
        start = end,
        end = Offset(end.x, end.y + vertical),
        strokeWidth = stroke,
        cap = StrokeCap.Round,
    )
}
