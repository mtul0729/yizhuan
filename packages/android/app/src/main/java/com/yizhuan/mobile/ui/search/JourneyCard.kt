package com.yizhuan.mobile.ui.search

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.JourneyLineDto
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.JourneyViewDto
import com.yizhuan.mobile.data.actualRoute
import com.yizhuan.mobile.data.journeyCopyText
import com.yizhuan.mobile.data.onlineLegKey
import com.yizhuan.mobile.state.LegOnlineUi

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
    val context = LocalContext.current

    Card(modifier = modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = "${route.fromStation} → ${route.toStation}",
                style = MaterialTheme.typography.titleLarge,
            )
            Row(
                verticalAlignment = Alignment.Bottom,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = view.header.durationText,
                    style = MaterialTheme.typography.headlineSmall,
                    color = MaterialTheme.colorScheme.primary,
                )
                Text(
                    text = "${view.departText} → ${view.arriveText}",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text(
                text = statisticsText(view),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            view.tight?.let { tight ->
                TightTransferBanner(
                    gapMinutes = tight.gapMinutes,
                    minTransferMinutes = tight.minTransferMinutes,
                )
            }
            HorizontalDivider()
            lines.forEach { line ->
                JourneyLine(line, onlineByLeg, onQueryOnline)
            }
            if (view.lines.size > 4) {
                TextButton(onClick = { expanded = !expanded }) {
                    Text(if (expanded) "收起行程" else "展开全部 ${view.lines.size} 段")
                }
            }
            HorizontalDivider()
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(
                    onClick = {
                        copyJourney(context, journeyCopyText(view))
                        Toast.makeText(context, "已复制行程", Toast.LENGTH_SHORT).show()
                    },
                ) {
                    Text("复制")
                }
                TextButton(onClick = { shareJourney(context, journeyCopyText(view)) }) {
                    Text("分享")
                }
                Spacer(Modifier.weight(1f))
                Text(
                    text = "方案 ${view.index}",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.align(Alignment.CenterVertically),
                )
            }
        }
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
) {
    when (line) {
        is JourneyLineDto.Leg -> LegLine(line, onlineByLeg, onQueryOnline)
        is JourneyLineDto.Wait -> Text(
            text = "等待 ${line.minutes} 分钟",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 4.dp),
        )

        is JourneyLineDto.City -> CityLine(line)
        is JourneyLineDto.Arrive -> Row(verticalAlignment = Alignment.CenterVertically) {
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
        Surface(
            color = MaterialTheme.colorScheme.secondaryContainer,
            shape = RoundedCornerShape(8.dp),
        ) {
            Text(
                text = leg.trainCode.ifBlank { "车次" },
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
            )
        }
        Column(Modifier.weight(1f)) {
            Text(
                text = "${leg.fromStation} → ${leg.toStation}",
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                text = "${leg.departText} → ${leg.arriveText} · ${leg.durationText}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            val platforms = platformText(leg.fromPlatform, leg.toPlatform)
            if (platforms.isNotEmpty()) {
                Text(
                    text = platforms,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            val onlineKey = onlineLegKey(
                trainCode = leg.trainCode,
                serviceDate = leg.onlineDate.ifBlank { leg.serviceDate },
                fromStation = leg.fromStation,
                toStation = leg.toStation,
            )
            OnlineLegSection(
                leg = leg,
                ui = onlineByLeg[onlineKey],
                onQuery = onQueryOnline,
            )
        }
    }
}

@Composable
private fun CityLine(line: JourneyLineDto.City) {
    Row(
        modifier = Modifier.fillMaxWidth(),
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
        )
        Text(
            text = "${line.city.minutes} 分钟",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

private fun visibleLines(
    view: JourneyViewDto,
    expanded: Boolean,
): List<JourneyLineDto> {
    if (expanded || view.lines.size <= 4) return view.lines
    val head = view.lines.take(2)
    val tail = view.lines.takeLast(1)
    return (head + tail).distinct()
}

private fun statisticsText(view: JourneyViewDto): String = buildString {
    append("换乘 ")
    append(view.transferCount)
    append(" 次 · 高铁 ")
    append(view.highSpeedLegs)
    append(" 段")
    if (view.header.spanDays > 0) {
        append(" · 跨 ")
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
