package com.yizhuan.mobile.ui.search

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyViewDto

internal const val COLLAPSED_LINE_LIMIT = 5

internal data class VisibleJourneyLines(
    val head: List<JourneyLineDto>,
    val tail: List<JourneyLineDto>,
    val omittedCount: Int,
)

internal fun visibleLines(
    view: JourneyViewDto,
    expanded: Boolean,
): VisibleJourneyLines {
    val lastLeg = view.lines.filterIsInstance<JourneyLineDto.Leg>().lastOrNull()?.leg
    val lines = view.lines.filterNot { line ->
        line is JourneyLineDto.Arrive &&
            lastLeg != null &&
            line.station == lastLeg.toStation &&
            line.arriveText == lastLeg.arriveText
    }
    if (expanded || view.lines.size <= COLLAPSED_LINE_LIMIT) {
        return VisibleJourneyLines(lines, emptyList(), 0)
    }

    val headCount = 2
    val lastLegIndex = lines.indexOfLast { it is JourneyLineDto.Leg }
    if (lastLegIndex < headCount) {
        return VisibleJourneyLines(lines, emptyList(), 0)
    }
    var tailStart = lastLegIndex
    if (lines[tailStart - 1] is JourneyLineDto.Wait) {
        tailStart -= 1
    }
    tailStart = tailStart.coerceAtLeast(headCount)
    val head = lines.take(headCount)
    val tail = lines.drop(tailStart)
    return VisibleJourneyLines(
        head = head,
        tail = tail,
        omittedCount = (lines.size - head.size - tail.size).coerceAtLeast(0),
    )
}

@Composable
internal fun CollapsedJourneyConnector(
    totalSegments: Int,
    onExpand: () -> Unit,
) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(120.dp),
        contentAlignment = Alignment.Center,
    ) {
        DashedJourneyLine(
            modifier = Modifier
                .width(2.dp)
                .fillMaxHeight(),
        )
        Column(
            modifier = Modifier
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 14.dp, vertical = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = "中间行程已省略",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            FilledTonalButton(
                onClick = onExpand,
                contentPadding = PaddingValues(horizontal = 18.dp, vertical = 0.dp),
                modifier = Modifier.heightIn(min = 44.dp),
            ) {
                Text(
                    text = "展开全部 $totalSegments 段",
                    maxLines = 1,
                    softWrap = false,
                )
            }
        }
    }
}

@Composable
private fun DashedJourneyLine(modifier: Modifier = Modifier) {
    val color = MaterialTheme.colorScheme.outline
    Canvas(modifier) {
        val dashHeight = 7.dp.toPx()
        val gapHeight = 6.dp.toPx()
        var y = 0f
        while (y < size.height) {
            drawLine(
                color = color,
                start = Offset(size.width / 2f, y),
                end = Offset(size.width / 2f, y + dashHeight),
                strokeWidth = size.width,
                cap = StrokeCap.Round,
            )
            y += dashHeight + gapHeight
        }
    }
}
