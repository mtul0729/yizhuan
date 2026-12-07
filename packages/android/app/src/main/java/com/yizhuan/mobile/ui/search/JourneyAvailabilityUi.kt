package com.yizhuan.mobile.ui.search

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.state.JourneyAvailability
import com.yizhuan.mobile.state.JourneyAvailabilityStats
import com.yizhuan.mobile.state.JourneyOnlineSummary
import com.yizhuan.mobile.state.OnlineVerificationUi
import com.yizhuan.mobile.ui.theme.LocalYizhuanExtendedColors

internal fun journeyAvailabilityLabel(availability: JourneyAvailability): String =
    when (availability) {
        JourneyAvailability.Available -> "全程有票"
        JourneyAvailability.Partial -> "部分有票"
        JourneyAvailability.SoldOut -> "无票"
        JourneyAvailability.NoTickets -> "未查到余票"
        JourneyAvailability.Unverified -> "待核验"
        JourneyAvailability.Failed -> "核验失败"
        JourneyAvailability.NotRunning -> "当日不开行"
    }

@Composable
internal fun JourneyAvailabilityBadge(summary: JourneyOnlineSummary) {
    val extended = LocalYizhuanExtendedColors.current
    val (container, content) = when (summary.availability) {
        JourneyAvailability.Available ->
            extended.departureContainer to extended.onDepartureContainer

        JourneyAvailability.Partial ->
            extended.dateContainer to extended.onDateContainer

        JourneyAvailability.NoTickets,
        JourneyAvailability.Unverified,
        JourneyAvailability.NotRunning ->
            MaterialTheme.colorScheme.surfaceVariant to
                MaterialTheme.colorScheme.onSurfaceVariant

        JourneyAvailability.SoldOut,
        JourneyAvailability.Failed,
        -> MaterialTheme.colorScheme.errorContainer to
            MaterialTheme.colorScheme.onErrorContainer
    }
    Surface(
        shape = CircleShape,
        color = container,
        contentColor = content,
    ) {
        Text(
            text = journeyAvailabilityLabel(summary.availability),
            style = MaterialTheme.typography.labelMedium,
            modifier = Modifier.padding(horizontal = 9.dp, vertical = 4.dp),
            maxLines = 1,
        )
    }
}

@Composable
internal fun AvailabilityFilterSection(
    stats: JourneyAvailabilityStats,
    removedNotRunning: Int,
    onlyAvailable: Boolean,
    onToggleOnlyAvailable: (Boolean) -> Unit,
    verification: OnlineVerificationUi,
    consentEnabled: Boolean,
    onVerify: () -> Unit,
    onCancel: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "余票",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            FilterChip(
                selected = onlyAvailable,
                onClick = { onToggleOnlyAvailable(!onlyAvailable) },
                label = { Text("只看有票") },
            )
        }
        val countText = if (onlyAvailable) {
            "显示 ${stats.availableJourneys} / ${stats.totalJourneys} 个全程有票方案"
        } else {
            "已核验 ${stats.verifiedJourneys} / ${stats.totalJourneys} 个方案"
        }
        Text(
            text = countText,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
        Text(
            text = "待核验 ${stats.pendingLegs} 个区间 · ${stats.pendingJourneys} 个方案",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (stats.noTicketsJourneys > 0) {
            Text(
                text = "未查到余票 ${stats.noTicketsJourneys} 个方案（可能尚未开售）",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (removedNotRunning > 0) {
            Text(
                text = "已按 12306 开行日历剔除 $removedNotRunning 个当日不开行的方案",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(
                onClick = onVerify,
                enabled = consentEnabled && !verification.running && stats.pendingLegs > 0,
            ) {
                Text("核验当前结果")
            }
            if (verification.running) {
                OutlinedButton(onClick = onCancel) {
                    Text("取消核验")
                }
            }
            if (!consentEnabled) {
                TextButton(onClick = onOpenSettings) {
                    Text("去设置")
                }
            }
        }
        val statusText = when {
            verification.running -> {
                "正在核验 ${verification.completed} / ${verification.total} 个区间，完成前结果可能不全。"
            }

            verification.message != null -> verification.message
            stats.pendingLegs > 0 -> {
                "只核验当前筛选后的区间；每轮最多 16 个唯一区间、8 秒预算。"
            }

            stats.totalLegs > 0 -> "当前筛选后的区间都已核验。"
            else -> null
        }
        if (statusText != null) {
            Text(
                text = statusText,
                style = MaterialTheme.typography.bodySmall,
                color = if (!consentEnabled) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
    }
}

@Composable
internal fun AvailabilityEmptyState(
    stats: JourneyAvailabilityStats,
    verification: OnlineVerificationUi,
    consentEnabled: Boolean,
    onVerify: () -> Unit,
    onCancel: () -> Unit,
    onOpenSettings: () -> Unit,
    onToggleOnlyAvailable: (Boolean) -> Unit,
) {
    val pending = stats.pendingJourneys > 0
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        shape = RoundedCornerShape(10.dp),
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = if (pending) {
                    "还有 ${stats.pendingJourneys} 个方案待核验"
                } else {
                    "已核验的 ${stats.totalJourneys} 个方案没有全程有票"
                },
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                text = if (pending) {
                    "已核验 ${stats.verifiedJourneys} / ${stats.totalJourneys} 个方案，" +
                        "还有 ${stats.pendingLegs} 个区间待核验。只有每段都核验且有可售席别，" +
                        "才会出现在“只看有票”里。"
                } else {
                    "其中售罄 ${stats.soldOutJourneys} 个、部分有票 " +
                        "${stats.partialJourneys} 个、未查到余票 " +
                        "${stats.noTicketsJourneys} 个、查询失败 ${stats.failedJourneys} 个。"
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
            )
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (pending && !verification.running && consentEnabled) {
                    OutlinedButton(onClick = onVerify) {
                        Text("核验当前结果")
                    }
                }
                if (verification.running) {
                    OutlinedButton(onClick = onCancel) {
                        Text("取消核验")
                    }
                }
                if (!consentEnabled) {
                    TextButton(onClick = onOpenSettings) {
                        Text("去设置")
                    }
                }
                OutlinedButton(onClick = { onToggleOnlyAvailable(false) }) {
                    Text("关闭只看有票")
                }
            }
            if (verification.running) {
                Text(
                    text = "正在核验 ${verification.completed} / ${verification.total} 个区间…",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSecondaryContainer,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
internal fun NotRunningEmptyState(
    removedNotRunning: Int,
    onOpenSettings: () -> Unit,
) {
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        shape = RoundedCornerShape(10.dp),
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = "当日不开行的方案已全部剔除",
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                text = "12306 开行日历确认 $removedNotRunning 个方案在乘车日不开行，" +
                    "这些方案不会显示，也不计入查询失败。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
            )
            TextButton(onClick = onOpenSettings) {
                Text("查看联网设置")
            }
        }
    }
}
