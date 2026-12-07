package com.yizhuan.mobile.ui

import android.app.TimePickerDialog
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.state.PRODUCT_MAX_TRANSFERS
import com.yizhuan.mobile.state.SearchModeOption
import com.yizhuan.mobile.state.SearchParameters
import com.yizhuan.mobile.state.TRAIN_TYPE_OPTIONS
import com.yizhuan.mobile.state.minutesToClock

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SearchOptionsScreen(
    parameters: SearchParameters,
    enabled: Boolean,
    onChange: (SearchParameters) -> Unit,
    onReset: () -> Unit,
    onDone: () -> Unit,
) {
    BackHandler(onBack = onDone)
    val update = { transform: (SearchParameters) -> SearchParameters ->
        onChange(transform(parameters))
    }
    val error = parameters.validationError()

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = "搜索参数",
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onReset, enabled = enabled) {
                Text("恢复默认")
            }
        }
        Text(
            text = "这些参数只影响本机离线搜索，不会上传。",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        SectionCard("路线与换乘") {
            Text(
                text = "搜索模式",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                SearchModeOption.entries.forEach { mode ->
                    FilterChip(
                        selected = parameters.mode == mode,
                        onClick = { update { it.copy(mode = mode) } },
                        enabled = enabled,
                        label = { Text(searchModeTitle(mode)) },
                    )
                }
            }
            Text(
                text = searchModeHint(parameters.mode),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            StepperRow(
                label = "最多中转",
                valueText = "${parameters.maxTransfers} 次",
                enabled = enabled,
                canDecrease = parameters.maxTransfers > 0,
                canIncrease = parameters.maxTransfers < PRODUCT_MAX_TRANSFERS,
                onDecrease = {
                    update { it.copy(maxTransfers = (it.maxTransfers - 1).coerceAtLeast(0)) }
                },
                onIncrease = {
                    update {
                        it.copy(
                            maxTransfers = (it.maxTransfers + 1)
                                .coerceAtMost(PRODUCT_MAX_TRANSFERS),
                        )
                    }
                },
            )
            StepperRow(
                label = "最小换乘",
                valueText = "${parameters.minTransferMinutes} 分钟",
                enabled = enabled,
                canDecrease = parameters.minTransferMinutes > 0,
                canIncrease = parameters.minTransferMinutes < 240,
                onDecrease = {
                    update {
                        it.copy(
                            minTransferMinutes = (it.minTransferMinutes - 5)
                                .coerceAtLeast(0),
                        )
                    }
                },
                onIncrease = {
                    update {
                        it.copy(
                            minTransferMinutes = (it.minTransferMinutes + 5)
                                .coerceAtMost(240),
                        )
                    }
                },
            )
            StepperRow(
                label = "结果条数",
                valueText = "${parameters.resultLimit} 条",
                enabled = enabled,
                canDecrease = parameters.resultLimit > 1,
                canIncrease = parameters.resultLimit < 200,
                onDecrease = {
                    update { it.copy(resultLimit = (it.resultLimit - 10).coerceAtLeast(1)) }
                },
                onIncrease = {
                    update { it.copy(resultLimit = (it.resultLimit + 10).coerceAtMost(200)) }
                },
            )
        }

        SectionCard("出发与到达时间") {
            CheckRow(
                label = "出发时间不限",
                checked = parameters.anyDepartureTime,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(anyDepartureTime = checked) }
                },
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                TimeField(
                    label = "最早出发",
                    minutes = parameters.earliestDeparture,
                    enabled = enabled && !parameters.anyDepartureTime,
                    modifier = Modifier.weight(1f),
                    onChange = { minutes ->
                        update { it.copy(earliestDeparture = minutes) }
                    },
                )
                TimeField(
                    label = "最晚出发",
                    minutes = parameters.latestDeparture,
                    enabled = enabled && !parameters.anyDepartureTime,
                    modifier = Modifier.weight(1f),
                    onChange = { minutes ->
                        update { it.copy(latestDeparture = minutes) }
                    },
                )
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                TimeField(
                    label = "最早到达",
                    minutes = parameters.earliestArrival,
                    enabled = enabled,
                    modifier = Modifier.weight(1f),
                    onChange = { minutes ->
                        update { it.copy(earliestArrival = minutes) }
                    },
                )
                TimeField(
                    label = "最晚到达",
                    minutes = parameters.latestArrival,
                    enabled = enabled,
                    modifier = Modifier.weight(1f),
                    onChange = { minutes ->
                        update { it.copy(latestArrival = minutes) }
                    },
                )
            }
            CheckRow(
                label = "只保留当天到达",
                checked = parameters.arrivalSameDay,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update {
                        it.copy(
                            arrivalSameDay = checked,
                            arrivalNextDay = if (checked) false else it.arrivalNextDay,
                        )
                    }
                },
            )
            CheckRow(
                label = "只保留次日到达",
                checked = parameters.arrivalNextDay,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update {
                        it.copy(
                            arrivalNextDay = checked,
                            arrivalSameDay = if (checked) false else it.arrivalSameDay,
                        )
                    }
                },
            )
        }

        SectionCard("同城与指定车站") {
            CheckRow(
                label = "出发站包含同城其他车站",
                checked = parameters.includeSameCityAtOrigin,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(includeSameCityAtOrigin = checked) }
                },
            )
            CheckRow(
                label = "目的站包含同城其他车站",
                checked = parameters.includeSameCityAtDestination,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(includeSameCityAtDestination = checked) }
                },
            )
            OutlinedTextField(
                value = parameters.transferStations,
                onValueChange = { value ->
                    update { current -> current.copy(transferStations = value) }
                },
                enabled = enabled,
                label = { Text("指定换乘站") },
                supportingText = { Text("用逗号或空格分隔，例如：济南西、徐州东") },
                modifier = Modifier.fillMaxWidth(),
            )
            CheckRow(
                label = "只允许在上述车站换乘",
                checked = parameters.restrictTransfersToStations,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(restrictTransfersToStations = checked) }
                },
            )
            OutlinedTextField(
                value = parameters.mustPassStations,
                onValueChange = { value ->
                    update { current -> current.copy(mustPassStations = value) }
                },
                enabled = enabled,
                label = { Text("必经站") },
                supportingText = { Text("所有方案都必须经过这些站，留空表示不限制") },
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = parameters.bannedTrainNumbers,
                onValueChange = { value ->
                    update { current -> current.copy(bannedTrainNumbers = value) }
                },
                enabled = enabled,
                label = { Text("排除车次") },
                supportingText = { Text("用逗号或空格分隔，例如：G1、D22") },
                modifier = Modifier.fillMaxWidth(),
            )
        }

        SectionCard("车型与席别") {
            Text(
                text = "允许的车型",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                TRAIN_TYPE_OPTIONS.forEach { (letter, label) ->
                    val selected = letter in parameters.allowedTypes
                    FilterChip(
                        selected = selected,
                        enabled = enabled && (selected || parameters.allowedTypes.length > 1),
                        onClick = {
                            val next = if (selected) {
                                parameters.allowedTypes.filterNot { it == letter }
                            } else {
                                SearchParameters.normalizeAllowedTypes(
                                    parameters.allowedTypes + letter,
                                )
                            }
                            update {
                                it.copy(
                                    allowedTypes = SearchParameters.normalizeAllowedTypes(next),
                                )
                            }
                        },
                        label = { Text("$letter $label") },
                    )
                }
            }
            CheckRow(
                label = "排除没有硬座的方案",
                checked = parameters.excludeNoHardSeat,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(excludeNoHardSeat = checked) }
                },
            )
            CheckRow(
                label = "排除只有软卧的方案",
                checked = parameters.excludeAllSoftSleeper,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(excludeAllSoftSleeper = checked) }
                },
            )
            CheckRow(
                label = "多换乘允许隔夜衔接",
                checked = parameters.allowOvernightTransfer,
                enabled = enabled,
                onCheckedChange = { checked ->
                    update { it.copy(allowOvernightTransfer = checked) }
                },
            )
        }

        Text(
            text = "当前车型：${
                parameters.allowedTypes.toCharArray().joinToString(" / ")
            }",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (error != null) {
            Text(
                text = error,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
            )
        }
        Button(
            onClick = onDone,
            enabled = enabled,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("完成")
        }
    }
}

@Composable
private fun SectionCard(title: String, content: @Composable () -> Unit) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(text = title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }
}

@Composable
private fun StepperRow(
    label: String,
    valueText: String,
    enabled: Boolean,
    canDecrease: Boolean,
    canIncrease: Boolean,
    onDecrease: () -> Unit,
    onIncrease: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
        )
        OutlinedButton(
            onClick = onDecrease,
            enabled = enabled && canDecrease,
            modifier = Modifier.width(52.dp),
        ) {
            Text("−")
        }
        Text(
            text = valueText,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier
                .width(92.dp)
                .padding(horizontal = 8.dp),
        )
        OutlinedButton(
            onClick = onIncrease,
            enabled = enabled && canIncrease,
            modifier = Modifier.width(52.dp),
        ) {
            Text("+")
        }
    }
}

@Composable
private fun CheckRow(
    label: String,
    checked: Boolean,
    enabled: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .toggleable(
                value = checked,
                enabled = enabled,
                role = Role.Checkbox,
                onValueChange = onCheckedChange,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked = checked, onCheckedChange = null, enabled = enabled)
        Text(
            text = label,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.padding(start = 6.dp),
        )
    }
}

@Composable
private fun TimeField(
    label: String,
    minutes: Int,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onChange: (Int) -> Unit,
) {
    val context = LocalContext.current
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        OutlinedButton(
            onClick = {
                TimePickerDialog(
                    context,
                    { _, hour, minute -> onChange(hour * 60 + minute) },
                    minutes / 60,
                    minutes % 60,
                    true,
                ).show()
            },
            enabled = enabled,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(minutesToClock(minutes))
        }
    }
}

private fun searchModeTitle(mode: SearchModeOption): String = when (mode) {
    SearchModeOption.Normal -> "普通"
    SearchModeOption.Multi -> "多换乘"
    SearchModeOption.Split -> "拆段"
}

private fun searchModeHint(mode: SearchModeOption): String = when (mode) {
    SearchModeOption.Normal -> "以最快到达为主，最多中转受上方设置限制。"
    SearchModeOption.Multi -> "优先比较换乘次数，适合接受多段接续的路线。"
    SearchModeOption.Split -> "尝试把直达方案拆成两段，用换乘换取更早到达。"
}
