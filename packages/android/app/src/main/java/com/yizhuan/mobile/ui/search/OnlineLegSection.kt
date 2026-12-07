package com.yizhuan.mobile.ui.search

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.data.JourneyLegDto
import com.yizhuan.mobile.data.OnlineEnhancementDto
import com.yizhuan.mobile.state.LegOnlineUi
import com.yizhuan.mobile.state.OnlineStatus

@Composable
internal fun OnlineLegSection(
    leg: JourneyLegDto,
    ui: LegOnlineUi?,
    onQuery: (JourneyLegDto) -> Unit,
) {
    when (ui?.status ?: OnlineStatus.Idle) {
        OnlineStatus.Idle -> OnlineQueryButton(onClick = { onQuery(leg) })

        OnlineStatus.Loading -> Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CircularProgressIndicator(
                modifier = Modifier.size(14.dp),
                strokeWidth = 2.dp,
            )
            Text(
                text = "正在查询余票…",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        OnlineStatus.Failed -> Column {
            Text(
                text = "余票查询失败：${ui?.error.orEmpty().ifBlank { "请稍后重试" }}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
            TextButton(onClick = { onQuery(leg) }) {
                Text("重试")
            }
        }

        OnlineStatus.Loaded -> {
            val result = ui?.result
            if (result == null) {
                OnlineQueryButton(onClick = { onQuery(leg) })
            } else {
                OnlineResult(result, onRefresh = { onQuery(leg) })
            }
        }
    }
}

@Composable
internal fun OnlineQueryButton(onClick: () -> Unit) {
    OutlinedButton(
        onClick = onClick,
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
    ) {
        Text("查余票", style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
private fun OnlineResult(
    result: OnlineEnhancementDto,
    onRefresh: () -> Unit,
) {
    Column(
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(
            text = "余票：${result.availability.summary()}",
            style = MaterialTheme.typography.bodySmall,
        )
        Text(
            text = "正晚点：${result.punctuality.summary()}",
            style = MaterialTheme.typography.bodySmall,
        )
        result.warnings.forEach { warning ->
            Text(
                text = "提示：$warning",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = "查询于 ${result.fetchedAt.ifBlank { "未知时间" }}",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.width(4.dp))
            TextButton(onClick = onRefresh) {
                Text("刷新")
            }
        }
    }
}
