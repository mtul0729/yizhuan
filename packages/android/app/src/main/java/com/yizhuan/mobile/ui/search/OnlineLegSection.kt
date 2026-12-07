package com.yizhuan.mobile.ui.search

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.isSeatAvailable
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.OnlineAvailabilityDto
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.data.OnlinePunctualityDto
import com.yizhuan.mobile.data.OnlineSeatDto
import com.yizhuan.mobile.state.LegOnlineUi
import com.yizhuan.mobile.state.OnlineStatus
import com.yizhuan.mobile.ui.theme.LocalYizhuanExtendedColors

@Composable
internal fun OnlineLegSection(
    leg: JourneyLegDto,
    ui: LegOnlineUi?,
    collapsed: Boolean,
    onToggleCollapsed: () -> Unit,
    onQuery: (JourneyLegDto) -> Unit,
) {
    when (ui?.status ?: OnlineStatus.Idle) {
        OnlineStatus.Idle -> OnlineQueryButton(onClick = { onQuery(leg) })
        OnlineStatus.Loading -> OnlineLoading()
        OnlineStatus.Failed -> OnlineFailure(
            message = ui?.error.orEmpty().ifBlank { "请稍后重试" },
            onRetry = { onQuery(leg) },
        )

        OnlineStatus.Loaded -> {
            val result = ui?.result
            if (result == null) {
                OnlineQueryButton(onClick = { onQuery(leg) })
            } else {
                OnlineResult(
                    result = result,
                    runStatus = ui?.runStatus.orEmpty(),
                    collapsed = collapsed,
                    onToggleCollapsed = onToggleCollapsed,
                    onRefresh = { onQuery(leg) },
                )
            }
        }
    }
}

@Composable
internal fun OnlineQueryButton(onClick: () -> Unit) {
    OutlinedButton(
        onClick = onClick,
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
        modifier = Modifier.heightIn(min = 48.dp),
    ) {
        Text(
            text = "查余票",
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun OnlineLoading() {
    OnlinePanel {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            CircularProgressIndicator(
                modifier = Modifier.size(16.dp),
                strokeWidth = 2.dp,
            )
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = "正在查询余票…",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    text = "12306 实时查询，通常几秒内返回",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun OnlineFailure(message: String, onRetry: () -> Unit) {
    OnlinePanel(containerColor = MaterialTheme.colorScheme.errorContainer) {
        Text(
            text = "余票查询失败",
            style = MaterialTheme.typography.labelLarge,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onErrorContainer,
        )
        Text(
            text = message,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onErrorContainer,
        )
        TextButton(
            onClick = onRetry,
            modifier = Modifier.heightIn(min = 48.dp),
            colors = ButtonDefaults.textButtonColors(
                contentColor = MaterialTheme.colorScheme.onErrorContainer,
            ),
        ) {
            Text("重试", maxLines = 1, softWrap = false)
        }
    }
}

@Composable
private fun OnlineResult(
    result: OnlineEnhancementDto,
    runStatus: String,
    collapsed: Boolean,
    onToggleCollapsed: () -> Unit,
    onRefresh: () -> Unit,
) {
    val availability = result.availability
    val presentation = availability.presentation(runStatus)
    OnlinePanel {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .clip(RoundedCornerShape(8.dp))
                .clickable(role = Role.Button, onClick = onToggleCollapsed)
                .semantics {
                    stateDescription = if (collapsed) "已收起" else "已展开"
                }
                .padding(vertical = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(1.dp),
            ) {
                Text(
                    text = "12306 余票",
                    style = MaterialTheme.typography.labelLarge,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = if (collapsed) {
                        "点按展开席别与正晚点"
                    } else {
                        "点按收起余票详情"
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.width(8.dp))
            OnlineStatusPill(text = presentation.label, tone = presentation.tone)
            Spacer(Modifier.width(4.dp))
            TextButton(
                onClick = onRefresh,
                contentPadding = PaddingValues(horizontal = 8.dp),
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Text(
                    text = "刷新",
                    style = MaterialTheme.typography.labelLarge,
                    maxLines = 1,
                    softWrap = false,
                )
            }
        }
        if (!collapsed) {
            AvailabilityBody(availability = availability, tone = presentation.tone)
            PunctualityBody(punctuality = result.punctuality)
            if (result.warnings.isNotEmpty()) {
                OnlineWarnings(result.warnings)
            }
            Text(
                text = result.fetchedAt.takeIf(String::isNotBlank)
                    ?.let { "12306 · 更新于 ${formatOnlineFetchedAt(it)}" }
                    ?: "12306 实时余票",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun AvailabilityBody(
    availability: OnlineAvailabilityDto,
    tone: AvailabilityTone,
) {
    if (tone == AvailabilityTone.Unavailable) {
        Text(
            text = availability.message.ifBlank { "12306 暂未返回余票信息，可稍后刷新" },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        return
    }
    if (availability.items.isEmpty()) {
        Text(
            text = availability.message.ifBlank { "暂无可售席别" },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    } else {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            availability.items.forEach { seat ->
                OnlineSeatRow(seat)
            }
        }
    }
    if (availability.exchange == true) {
        Text(
            text = "可积分兑换",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.primary,
        )
    }
}

@Composable
private fun OnlineSeatRow(seat: OnlineSeatDto) {
    val available = seat.isSeatAvailable()
    val container = if (available) {
        MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.55f)
    } else {
        MaterialTheme.colorScheme.surface.copy(alpha = 0.9f)
    }
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {},
        shape = RoundedCornerShape(10.dp),
        color = container,
        border = BorderStroke(
            1.dp,
            MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.7f),
        ),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = seat.seat.ifBlank { "未知席别" },
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    text = seat.countLabel(),
                    style = MaterialTheme.typography.labelLarge,
                    fontWeight = FontWeight.SemiBold,
                    color = if (available) {
                        MaterialTheme.colorScheme.primary
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                    maxLines = 1,
                    softWrap = false,
                )
            }
            Text(
                text = seat.priceLabel(),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun PunctualityBody(punctuality: OnlinePunctualityDto) {
    val unavailable = punctuality.status != "ok"
    val tone = when {
        unavailable -> AvailabilityTone.Unavailable
        (punctuality.delayMinutes ?: 0) > 0 -> AvailabilityTone.Partial
        else -> AvailabilityTone.Available
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = "正晚点",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            OnlineStatusPill(
                text = if (unavailable) "暂无数据" else punctuality.compactSummary(),
                tone = tone,
            )
        }
        if (unavailable && punctuality.message.isNotBlank()) {
            Text(
                text = punctuality.message,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun OnlineWarnings(warnings: List<String>) {
    val extended = LocalYizhuanExtendedColors.current
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(10.dp),
        color = extended.dateContainer,
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            warnings.forEach { warning ->
                Text(
                    text = "提示：$warning",
                    style = MaterialTheme.typography.labelSmall,
                    color = extended.onDateContainer,
                )
            }
        }
    }
}

@Composable
private fun OnlineStatusPill(text: String, tone: AvailabilityTone) {
    val (container, content) = tone.pillColors()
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
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun AvailabilityTone.pillColors(): Pair<Color, Color> {
    val extended = LocalYizhuanExtendedColors.current
    return when (this) {
        AvailabilityTone.Available ->
            MaterialTheme.colorScheme.primaryContainer to
                MaterialTheme.colorScheme.onPrimaryContainer

        AvailabilityTone.Partial ->
            extended.dateContainer to extended.onDateContainer

        AvailabilityTone.SoldOut, AvailabilityTone.Empty ->
            MaterialTheme.colorScheme.surfaceVariant to
                MaterialTheme.colorScheme.onSurfaceVariant

        AvailabilityTone.Unavailable ->
            MaterialTheme.colorScheme.errorContainer to
                MaterialTheme.colorScheme.onErrorContainer
    }
}

@Composable
private fun OnlinePanel(
    modifier: Modifier = Modifier,
    containerColor: Color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.32f),
    content: @Composable ColumnScope.() -> Unit,
) {
    Surface(
        modifier = modifier
            .fillMaxWidth()
            .semantics { liveRegion = LiveRegionMode.Polite },
        shape = RoundedCornerShape(14.dp),
        color = containerColor,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
            content = content,
        )
    }
}
