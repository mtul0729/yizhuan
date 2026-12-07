package com.yizhuan.mobile.ui.search

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import com.yizhuan.mobile.state.journeyOnlineSummary
import com.yizhuan.mobile.state.JourneyOnlineSummary
import com.yizhuan.mobile.ui.theme.LocalYizhuanExtendedColors

private const val COLLAPSED_LINE_LIMIT = 5
private val TRAIN_BADGE_WIDTH = 56.dp
private val LEG_ROW_GAP = 10.dp

@Composable
fun JourneyCard(
    view: JourneyViewDto,
    modifier: Modifier = Modifier,
    onlineByLeg: Map<String, LegOnlineUi> = emptyMap(),
    collapsedOnline: Set<String> = emptySet(),
    onToggleOnlineCollapsed: (String) -> Unit = {},
    onQueryOnline: (JourneyLegDto) -> Unit = {},
) {
    val route = actualRoute(view)
    var expanded by rememberSaveable(view.signature) { mutableStateOf(false) }
    val lines = visibleLines(view, expanded)
    val compactDirect = view.transferCount == 0 &&
        view.lines.count { it is JourneyLineDto.Leg } == 1
    val context = LocalContext.current
    val actions = remember(context) { journeyActions(context) }
    val availability = remember(view, onlineByLeg) {
        journeyOnlineSummary(view, onlineByLeg)
    }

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
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            JourneyHeader(view = view, route = route, availability = availability)
            view.tight?.let { tight ->
                TightTransferBanner(
                    gapMinutes = tight.gapMinutes,
                    minTransferMinutes = tight.minTransferMinutes,
                )
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            lines.forEach { line ->
                JourneyLine(
                    line = line,
                    onlineByLeg = onlineByLeg,
                    onQueryOnline = onQueryOnline,
                    compactDirect = compactDirect,
                    collapsedOnline = collapsedOnline,
                    onToggleOnlineCollapsed = onToggleOnlineCollapsed,
                )
            }
            if (view.lines.size > COLLAPSED_LINE_LIMIT) {
                TextButton(onClick = { expanded = !expanded }) {
                    Text(if (expanded) "收起行程" else "展开全部 ${view.lines.size} 段")
                }
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedButton(
                    onClick = {
                        val feedback = actions.copy(journeyCopyText(view))
                        Toast.makeText(
                            context,
                            feedback.message.orEmpty(),
                            Toast.LENGTH_SHORT,
                        ).show()
                    },
                    contentPadding = PaddingValues(horizontal = 18.dp, vertical = 0.dp),
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 48.dp),
                ) {
                    Text("复制", maxLines = 1, softWrap = false)
                }
                OutlinedButton(
                    onClick = {
                        actions.share(journeyCopyText(view)).message?.let { message ->
                            Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
                        }
                    },
                    contentPadding = PaddingValues(horizontal = 18.dp, vertical = 0.dp),
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 48.dp),
                ) {
                    Text("分享", maxLines = 1, softWrap = false)
                }
            }
        }
    }
}

@Composable
private fun JourneyHeader(
    view: JourneyViewDto,
    route: ActualRoute,
    availability: JourneyOnlineSummary,
) {
    val extended = LocalYizhuanExtendedColors.current
    val direct = view.transferCount == 0

    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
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
                container = if (direct) extended.departureContainer else extended.dateContainer,
                content = if (direct) {
                    extended.onDepartureContainer
                } else {
                    extended.onDateContainer
                },
            )
        }
        ScheduleBlock(view = view, route = route)
        val statistics = statisticsText(view)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = statistics,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            JourneyAvailabilityBadge(availability)
        }
    }
}

@Composable
private fun ScheduleBlock(
    view: JourneyViewDto,
    route: ActualRoute,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        ScheduleEndpoint(
            time = view.departText.ifBlank { "--:--" },
            station = route.fromStation.ifBlank { "--" },
            alignment = Alignment.Start,
            modifier = Modifier.weight(1f),
        )
        ScheduleConnector(
            durationText = view.header.durationText.ifBlank {
                "${view.durationMinutes} 分钟"
            },
            modifier = Modifier.width(88.dp),
        )
        ScheduleEndpoint(
            time = view.arriveText.ifBlank { "--:--" },
            station = route.toStation.ifBlank { "--" },
            alignment = Alignment.End,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun ScheduleEndpoint(
    time: String,
    station: String,
    alignment: Alignment.Horizontal,
    modifier: Modifier,
) {
    Column(
        modifier = modifier,
        horizontalAlignment = alignment,
    ) {
        Text(
            text = time,
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            text = station,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun ScheduleConnector(
    durationText: String,
    modifier: Modifier,
) {
    Column(
        modifier = modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Text(
            text = durationText,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .size(5.dp)
                    .background(MaterialTheme.colorScheme.outline, CircleShape),
            )
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(1.dp)
                    .background(MaterialTheme.colorScheme.outlineVariant),
            )
            Box(
                modifier = Modifier
                    .size(5.dp)
                    .background(MaterialTheme.colorScheme.outline, CircleShape),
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
    collapsedOnline: Set<String>,
    onToggleOnlineCollapsed: (String) -> Unit,
) {
    when (line) {
        is JourneyLineDto.Leg ->
            if (compactDirect) {
                DirectLegLine(
                    line = line,
                    onlineByLeg = onlineByLeg,
                    onQueryOnline = onQueryOnline,
                    collapsedOnline = collapsedOnline,
                    onToggleOnlineCollapsed = onToggleOnlineCollapsed,
                )
            } else {
                LegLine(
                    line = line,
                    onlineByLeg = onlineByLeg,
                    onQueryOnline = onQueryOnline,
                    collapsedOnline = collapsedOnline,
                    onToggleOnlineCollapsed = onToggleOnlineCollapsed,
                )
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
    collapsedOnline: Set<String>,
    onToggleOnlineCollapsed: (String) -> Unit,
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
            text = compactPlatformText(leg.fromPlatform, leg.toPlatform)
                .ifBlank { "直达运行" },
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
        Box(Modifier.padding(start = 42.dp)) {
            OnlineLegSection(
                leg = leg,
                ui = ui,
                collapsed = onlineKey in collapsedOnline,
                onToggleCollapsed = { onToggleOnlineCollapsed(onlineKey) },
                onQuery = onQueryOnline,
            )
        }
    }
}

@Composable
private fun WaitLine(minutes: Int) {
    val extended = LocalYizhuanExtendedColors.current
    Surface(
        modifier = Modifier.padding(start = TRAIN_BADGE_WIDTH + LEG_ROW_GAP),
        shape = RoundedCornerShape(8.dp),
        color = extended.dateContainer,
    ) {
        Text(
            text = "换乘等待 $minutes 分钟",
            style = MaterialTheme.typography.labelMedium,
            color = extended.onDateContainer,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
        )
    }
}

@Composable
private fun LegLine(
    line: JourneyLineDto.Leg,
    onlineByLeg: Map<String, LegOnlineUi>,
    onQueryOnline: (JourneyLegDto) -> Unit,
    collapsedOnline: Set<String>,
    onToggleOnlineCollapsed: (String) -> Unit,
) {
    val leg = line.leg
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(LEG_ROW_GAP),
        verticalAlignment = Alignment.Top,
    ) {
        TrainBadge(leg.trainCode)
        Column(modifier = Modifier.weight(1f)) {
            TimelineStationRow(
                station = leg.fromStation,
                time = leg.departText,
                filled = true,
            )
            TimelineConnector(durationText = leg.durationText)
            TimelineStationRow(
                station = leg.toStation,
                time = leg.arriveText,
                filled = false,
            )
            val platforms = compactPlatformText(leg.fromPlatform, leg.toPlatform)
            val onlineKey = onlineLegKey(
                trainCode = leg.trainCode,
                serviceDate = leg.onlineDate.ifBlank { leg.serviceDate },
                fromStation = leg.fromStation,
                toStation = leg.toStation,
            )
            val ui = onlineByLeg[onlineKey]
            val idle = ui == null || ui.status == OnlineStatus.Idle
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp, top = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = platforms.ifBlank { "暂无站台信息" },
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
                Box(Modifier.padding(start = 16.dp, top = 4.dp)) {
                    OnlineLegSection(
                        leg = leg,
                        ui = ui,
                        collapsed = onlineKey in collapsedOnline,
                        onToggleCollapsed = { onToggleOnlineCollapsed(onlineKey) },
                        onQuery = onQueryOnline,
                    )
                }
            }
        }
    }
}

@Composable
private fun TimelineStationRow(
    station: String,
    time: String,
    filled: Boolean,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(8.dp)
                .then(
                    if (filled) {
                        Modifier.background(MaterialTheme.colorScheme.primary, CircleShape)
                    } else {
                        Modifier.border(
                            width = 2.dp,
                            color = MaterialTheme.colorScheme.outline,
                            shape = CircleShape,
                        )
                    },
                ),
        )
        Spacer(Modifier.width(8.dp))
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
private fun TimelineConnector(durationText: String) {
    Row(
        modifier = Modifier.height(18.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .width(8.dp)
                .fillMaxHeight(),
            contentAlignment = Alignment.Center,
        ) {
            Box(
                modifier = Modifier
                    .width(2.dp)
                    .fillMaxHeight()
                    .background(
                        color = MaterialTheme.colorScheme.outlineVariant,
                        shape = RoundedCornerShape(1.dp),
                    ),
            )
        }
        Spacer(Modifier.width(8.dp))
        Text(
            text = durationText,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun TrainBadge(trainCode: String) {
    Surface(
        modifier = Modifier.width(TRAIN_BADGE_WIDTH),
        color = MaterialTheme.colorScheme.secondaryContainer,
        shape = RoundedCornerShape(8.dp),
    ) {
        Text(
            text = trainCode.ifBlank { "车次" },
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSecondaryContainer,
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp),
            textAlign = TextAlign.Center,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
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
    0 -> if (view.highSpeedLegs > 0) "高铁直达" else "直达"
    1 -> "1 次换乘"
    else -> "${view.transferCount} 次换乘"
}

private fun statisticsText(view: JourneyViewDto): String = buildString {
    if (view.transferCount > 0) {
        if (view.highSpeedLegs > 0) {
            append("高铁 ")
            append(view.highSpeedLegs)
            append(" 段")
        } else if (view.lines.any { it is JourneyLineDto.Leg }) {
            append("普速")
        }
    }
    transferStations(view).takeIf { it.isNotEmpty() }?.let { stations ->
        if (isNotEmpty()) append(" · ")
        append(stations)
        append(" 换乘")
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

private fun transferStations(view: JourneyViewDto): String {
    val legs = view.lines.filterIsInstance<JourneyLineDto.Leg>()
    return legs.zipWithNext { _, next -> next.leg.fromStation }
        .filter { it.isNotBlank() }
        .distinct()
        .joinToString("/")
}

private fun compactPlatformText(fromPlatform: String, toPlatform: String): String = when {
    fromPlatform.isNotBlank() && toPlatform.isNotBlank() ->
        "上 $fromPlatform 站台 · 下 $toPlatform 站台"
    fromPlatform.isNotBlank() -> "上 $fromPlatform 站台"
    toPlatform.isNotBlank() -> "下 $toPlatform 站台"
    else -> ""
}

private fun journeyActions(context: Context): JourneyActions = JourneyActions(
    copyText = { text -> copyJourney(context, text) },
    shareText = { text -> shareJourney(context, text) },
)

private fun copyJourney(context: Context, text: String): Boolean {
    if (text.isBlank()) return false
    val clipboard = context.getSystemService(ClipboardManager::class.java) ?: return false
    return runCatching {
        clipboard.setPrimaryClip(ClipData.newPlainText("行程", text))
    }.isSuccess
}

private fun shareJourney(context: Context, text: String): Boolean {
    if (text.isBlank()) return false
    val intent = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_TEXT, text)
    }
    @Suppress("DEPRECATION")
    val hasTarget = context.packageManager
        .queryIntentActivities(intent, 0)
        .isNotEmpty()
    if (!hasTarget) return false
    return try {
        context.startActivity(Intent.createChooser(intent, "分享行程"))
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }
}
