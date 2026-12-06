package com.yizhuan.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.foundation.clickable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.Alignment
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.text.selection.SelectionContainer
import com.yizhuan.mobile.state.AppUiState
import com.yizhuan.mobile.state.StationTarget
import com.yizhuan.mobile.ui.search.SearchResults

@Composable
fun SearchScreen(
    state: AppUiState,
    onOpenStationPicker: (StationTarget) -> Unit,
    onDateChanged: (String) -> Unit,
    onSearch: () -> Unit,
    onRelaxTransfer: () -> Unit,
) {
    val dateFocus = remember { FocusRequester() }
    val outcome = state.searchOutcome

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(
            text = dataSummary(state),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        StationField(
            label = "出发站",
            value = state.from,
            placeholder = "点击选择出发站",
            enabled = !state.busy,
            onClick = { onOpenStationPicker(StationTarget.From) },
        )
        StationField(
            label = "目的站",
            value = state.to,
            placeholder = "点击选择目的站",
            enabled = !state.busy,
            onClick = { onOpenStationPicker(StationTarget.To) },
        )
        FieldLabel("乘车日期（可留空）")
        OutlinedTextField(
            value = state.date,
            onValueChange = onDateChanged,
            singleLine = true,
            enabled = !state.busy,
            placeholder = { Text("YYYY-MM-DD") },
            keyboardOptions = KeyboardOptions(
                keyboardType = KeyboardType.Ascii,
                imeAction = ImeAction.Done,
            ),
            keyboardActions = KeyboardActions(onDone = { onSearch() }),
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(dateFocus),
        )
        Button(
            onClick = onSearch,
            enabled = !state.busy,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("查询")
        }

        BusyMessage(state.busyMessage, Modifier.fillMaxWidth())
        StatusMessage(state.searchMessage, Modifier.fillMaxWidth())

        when {
            outcome != null -> SearchResults(
                outcome = outcome,
                queryFrom = state.lastQueryFrom.ifBlank { state.from },
                queryTo = state.lastQueryTo.ifBlank { state.to },
                canRelaxTransfer = state.minTransferMinutes > 5,
                onEditDate = { dateFocus.requestFocus() },
                onEditStations = { onOpenStationPicker(StationTarget.From) },
                onRelaxTransfer = onRelaxTransfer,
            )

            state.resultText.isNotBlank() -> {
                Card(modifier = Modifier.fillMaxWidth()) {
                    SelectionContainer {
                        Text(
                            text = state.resultText,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.padding(18.dp),
                        )
                    }
                }
            }

            else -> Text(
                text = "查询结果会显示在这里。",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun StationField(
    label: String,
    value: String,
    placeholder: String,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    OutlinedCard(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, onClick = onClick),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = label,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = value.ifBlank { placeholder },
                    style = MaterialTheme.typography.bodyLarge,
                    color = if (value.isBlank()) {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    } else {
                        MaterialTheme.colorScheme.onSurface
                    },
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = "选择",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

private fun dataSummary(state: AppUiState): String = buildString {
    append(if (state.dataStatus.ready) "数据已就绪" else "数据尚未就绪")
    state.dataStatus.serviceDate.takeIf { it.isNotEmpty() }?.let {
        append(" · 服务日 ").append(it)
    }
    state.dataStatus.dataVersion.takeIf { it.isNotEmpty() }?.let {
        append(" · 版本 ").append(it)
    }
}
