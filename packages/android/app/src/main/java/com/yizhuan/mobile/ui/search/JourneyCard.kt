package com.yizhuan.mobile.ui.search

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.ActualRoute
import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.actualRoute
import com.yizhuan.mobile.data.journeyCopyText
import com.yizhuan.mobile.data.onlineLegKey
import com.yizhuan.mobile.state.LegOnlineUi
import com.yizhuan.mobile.state.OnlineStatus

private const val COLLAPSED_LINE_LIMIT = 5

@Composable
fun JourneyCard(
    view: JourneyViewDto,
    modifier: Modifier = Modifier,
    onlineByLeg: Map<String, LegOnlineUi> = emptyMap(),
    onQueryOnline: (JourneyLegDto) -> Unit = {},
) {
    val route = actualRoute(view)
    var expanded by rememberSaveable(view.signature) { mutableStateOf(false) }
    val lines = visibleLines(view, expanded)
    val compactDirect = view.transferCount == 0 &&
        view.lines.count { it is JourneyLineDto.Leg } == 1
    val context = LocalContext.current

    OutlinedCard(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.outlinedCardColors(
            containerColor = MaterialTheme.colorScheme.surface,
        ),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            JourneyHeader(view = view, route = route)
            view.tight?.let { tight ->
                TightTransferBanner(
                    gapMinutes = tight.gapMinutes,
                    minTransferMinutes = tight.minTransferMinutes,
                )
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            lines.forEach { line ->
                JourneyLine(line, onlineByLeg, onQueryOnline, compactDirect)
            }
            if (view.lines.size > COLLAPSED_LINE_LIMIT) {
                TextButton(onClick = { expanded = !expanded }) {
                    Text(if (expanded) "收起行程" else "展开全部 ${view.lines.size} 段")
                }
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(
                    onClick = {
                        copyJourney(context, journeyCopyText(view))
                        Toast.makeText(context, "已复制行程", Toast.LENGTH_SHORT).show()
                    },
                    colors = ButtonDefaults.textButtonColors(
                        contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                    ),
                ) {
                    Text("复制")
                }
                TextButton(
                    onClick = { shareJourney(context, journeyCopyText(view)) },
                    colors = ButtonDefaults.textButtonColors(
                        contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                    ),
                ) {
                    Text("分享")
                }
            }
        }
    }
}

@Composable
private fun JourneyHeader(
    view: JourneyViewDto,
    route: ActualRoute,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "方案 ${view.index}",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.weight(1f))
            StatusPill(
                text = transferSummary(view),
                container = MaterialTheme.colorScheme.surfaceVariant,
                content = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = view.departText.ifBlank { "--:--" },
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = "→",
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.outline,
            )
            Text(
                text = view.arriveText.ifBlank { "--:--" },
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
                textAlign = TextAlign.End,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            text = "${route.fromStation} → ${route.toStation}",
            style = MaterialTheme.typography.titleMedium,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StatusPill(
                text = view.header.durationText.ifBlank { "${view.durationMinutes} 分钟" },
                container = MaterialTheme.colorScheme.primaryContainer,
                content = MaterialTheme.colorScheme.onPrimaryContainer,
            )
            Text(
                text = statisticsText(view),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun StatusPill(
    text: String,
    container: Color,
    content: Color,
) {
    Surface(
        shape = CircleShape,
        color = container,
        contentColor = content,
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelMedium,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
            maxLines = 1,
        )
    }
}

@Composable
private fun TightTransferBanner(
    gapMinutes: Int,
    minTransferMinutes: Int,
) {
    Surface(
        color = MaterialTheme.colorScheme.errorContainer,
        shape = RoundedCornerShape(10.dp),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
        ) {
            Text(
                text = "紧接续",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onErrorContainer,
            )
            Text(
                text = "换乘间隔只有 $gapMinutes 分钟，建议至少 $minTransferMinutes 分钟",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onErrorContainer,
            )
        }
    }
}

@Composable
private fun JourneyLine(
    line: JourneyLineDto,
    onlineByLeg: Map<String, LegOnlineUi>,
    onQueryOnline: (JourneyLegDto) -> Unit,
    compactDirect: Boolean,
) {
    when (line) {
        is JourneyLineDto.Leg ->
            if (compactDirect) {
                DirectLegLine(line, onlineByLeg, onQueryOnline)
            } else {
                LegLine(line, onlineByLeg, onQueryOnline)
            }
        is JourneyLineDto.Wait -> WaitLine(line.minutes)
        is JourneyLineDto.City -> CityLine(line)
        is JourneyLineDto.Arrive -> Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 42.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "到达 ${line.station}",
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = line.arriveText,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        is JourneyLineDto.Unknown -> Text(
            text = "未识别的行程段：${line.kind.ifBlank { "未知" }}",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun DirectLegLine(
    line: JourneyLineDto.Leg,
    onlineByLeg: Map<String, LegOnlineUi>,
    onQueryOnline: (JourneyLegDto) -> Unit,
) {
    val leg = line.leg
    val onlineKey = onlineLegKey(
        trainCode = leg.trainCode,
        serviceDate = leg.onlineDate.ifBlank { leg.serviceDate },
        fromStation = leg.fromStation,
        toStation = leg.toStation,
    )
    val ui = onlineByLeg[onlineKey]
    val idle = ui == null || ui.status == OnlineStatus.Idle
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TrainBadge(leg.trainCode)
        Text(
            text = platformText(leg.fromPlatform, leg.toPlatform),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (idle) {
            OnlineQueryButton(onClick = { onQueryOnline(leg) })
        }
    }
    if (!idle) {
        OnlineLegSection(
            leg = leg,
            ui = ui,
            onQuery = onQueryOnline,
        )
    }
}

@Composable
private fun WaitLine(minutes: Int) {
    Surface(
        modifier = Modifier.padding(start = 42.dp),
        shape = RoundedCornerShape(8.dp),
        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f),
    ) {
        Text(
            text = "换乘等待 $minutes 分钟",
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
        )
    }
}

@Composable
private fun LegLine(
    line: JourneyLineDto.Leg,
    onlineByLeg: Map<String, LegOnlineUi>,
    onQueryOnline: (JourneyLegDto) -> Unit,
) {
    val leg = line.leg
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.Top,
    ) {
        TrainBadge(leg.trainCode)
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            StationTimeRow(station = leg.fromStation, time = leg.departText)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    modifier = Modifier
                        .padding(start = 2.dp)
                        .width(2.dp)
                        .height(16.dp)
                        .background(
                            color = MaterialTheme.colorScheme.outlineVariant,
                            shape = RoundedCornerShape(1.dp),
                        ),
                )
                Text(
                    text = leg.durationText,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = 8.dp),
                )
            }
            StationTimeRow(station = leg.toStation, time = leg.arriveText)
            val platforms = platformText(leg.fromPlatform, leg.toPlatform)
            val onlineKey = onlineLegKey(
                trainCode = leg.trainCode,
                serviceDate = leg.onlineDate.ifBlank { leg.serviceDate },
                fromStation = leg.fromStation,
                toStation = leg.toStation,
            )
            val ui = onlineByLeg[onlineKey]
            val idle = ui == null || ui.status == OnlineStatus.Idle
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = platforms,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (idle) {
                    OnlineQueryButton(onClick = { onQueryOnline(leg) })
                }
            }
            if (!idle) {
                OnlineLegSection(
                    leg = leg,
                    ui = ui,
                    onQuery = onQueryOnline,
                )
            }
        }
    }
}

@Composable
private fun TrainBadge(trainCode: String) {
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        shape = RoundedCornerShape(8.dp),
    ) {
        Text(
            text = trainCode.ifBlank { "车次" },
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSecondaryContainer,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
        )
    }
}

@Composable
private fun StationTimeRow(
    station: String,
    time: String,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = station,
            style = MaterialTheme.typography.titleSmall,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            text = time,
            style = MaterialTheme.typography.titleSmall,
            maxLines = 1,
        )
    }
}

@Composable
private fun CityLine(line: JourneyLineDto.City) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(8.dp),
        color = MaterialTheme.colorScheme.secondaryContainer.copy(alpha = 0.5f),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "同城接驳",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
            )
            Text(
                text = "${line.city.fromStation} → ${line.city.toStation}",
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.weight(1f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = "${line.city.minutes} 分钟",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

private fun visibleLines(
    view: JourneyViewDto,
    expanded: Boolean,
): List<JourneyLineDto> {
    val candidates = if (expanded || view.lines.size <= COLLAPSED_LINE_LIMIT) {
        view.lines
    } else {
        val head = view.lines.take(2)
        val lastLegIndex = view.lines.indexOfLast { it is JourneyLineDto.Leg }
        var tailStart = lastLegIndex.coerceAtLeast(0)
        if (tailStart > 0 && view.lines[tailStart - 1] is JourneyLineDto.Wait) {
            tailStart -= 1
        }
        val tail = view.lines.drop(tailStart)
        (head + tail).distinct()
    }
    val lastLeg = view.lines.filterIsInstance<JourneyLineDto.Leg>().lastOrNull()?.leg
    return candidates.filterNot { line ->
        line is JourneyLineDto.Arrive &&
            lastLeg != null &&
            line.station == lastLeg.toStation &&
            line.arriveText == lastLeg.arriveText
    }
}

private fun transferSummary(view: JourneyViewDto): String = when (view.transferCount) {
    0 -> "直达"
    1 -> "1 次换乘"
    else -> "${view.transferCount} 次换乘"
}

private fun statisticsText(view: JourneyViewDto): String = buildString {
    if (view.highSpeedLegs > 0) {
        append("高铁 ")
        append(view.highSpeedLegs)
        append(" 段")
    } else if (view.lines.any { it is JourneyLineDto.Leg }) {
        append("普速")
    }
    if (view.header.cityLegCount > 0) {
        if (isNotEmpty()) append(" · ")
        append("同城接驳 ")
        append(view.header.cityLegCount)
        append(" 段")
    }
    if (view.header.spanDays > 0) {
        if (isNotEmpty()) append(" · ")
        append("跨 ")
        append(view.header.spanDays)
        append(" 天")
    }
}

private fun platformText(fromPlatform: String, toPlatform: String): String = buildList {
    if (fromPlatform.isNotBlank()) add("上车 ${fromPlatform} 站台")
    if (toPlatform.isNotBlank()) add("下车 ${toPlatform} 站台")
}.joinToString(" · ")

private fun copyJourney(context: Context, text: String) {
    val clipboard = context.getSystemService(ClipboardManager::class.java)
    clipboard?.setPrimaryClip(ClipData.newPlainText("行程", text))
}

private fun shareJourney(context: Context, text: String) {
    val intent = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_TEXT, text)
    }
    context.startActivity(Intent.createChooser(intent, "分享行程"))
}
