package com.yizhuan.mobile.ui

import androidx.activity.compose.BackHandler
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
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.state.AppUiState

@Composable
fun SettingsScreen(
    state: AppUiState,
    onImportZip: () -> Unit,
    onImport: () -> Unit,
    onSourceInputChanged: (String) -> Unit,
    onPaste: () -> Unit,
    onConnect: () -> Unit,
    onClearSource: () -> Unit,
    onUpdateSource: () -> Unit,
    onOnlineConsentChanged: (Boolean) -> Unit,
    onDone: () -> Unit,
) {
    BackHandler(onBack = onDone)
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(
            text = "数据状态",
            style = MaterialTheme.typography.titleLarge,
        )
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = dataStatusText(state),
                    style = MaterialTheme.typography.bodyLarge,
                )
                Button(
                    onClick = onImportZip,
                    enabled = !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("选择 .zip 文件")
                }
                TextButton(
                    onClick = onImport,
                    enabled = !state.busy,
                ) {
                    Text("或从目录导入（备选）")
                }
                StatusMessage(state.importMessage)
            }
        }

        Text(
            text = "数据源",
            style = MaterialTheme.typography.titleLarge,
        )
        Text(
            text = sourceStatusText(state),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        OutlinedTextField(
            value = state.sourceInput,
            onValueChange = onSourceInputChanged,
            enabled = !state.busy,
            minLines = 3,
            maxLines = 8,
            label = { Text("source.json 地址或内容") },
            supportingText = { Text("支持 URL，或直接粘贴完整 JSON") },
            keyboardOptions = KeyboardOptions(
                keyboardType = KeyboardType.Ascii,
                imeAction = ImeAction.Done,
            ),
            keyboardActions = KeyboardActions(onDone = { onConnect() }),
            modifier = Modifier.fillMaxWidth(),
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            OutlinedButton(
                onClick = onPaste,
                enabled = !state.busy,
                modifier = Modifier.weight(1f),
            ) {
                Text("粘贴")
            }
            Button(
                onClick = onConnect,
                enabled = !state.busy,
                modifier = Modifier.weight(1f),
            ) {
                Text("连接并导入")
            }
        }
        StatusMessage(state.sourceMessage)
        OutlinedButton(
            onClick = onUpdateSource,
            enabled = !state.busy && state.sourceStatus.configured,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("从数据源更新")
        }
        TextButton(
            onClick = onClearSource,
            enabled = !state.busy && state.sourceStatus.configured,
        ) {
            Text("移除数据源设置")
        }
        Text(
            text = "移除数据源不会删除已经导入的数据。",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        Text(
            text = "在线查询",
            style = MaterialTheme.typography.titleLarge,
        )
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "启用 12306 在线查询",
                            style = MaterialTheme.typography.bodyLarge,
                        )
                        Text(
                            text = state.onlineConsent.message,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Switch(
                        checked = state.onlineConsent.enabled,
                        onCheckedChange = onOnlineConsentChanged,
                        enabled = !state.busy,
                    )
                }
                Text(
                    text = "开启后会访问 12306 的非免费服务，可能受其条款约束；" +
                        "只查询本人需要的信息，可随时关闭。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                state.onlineConsent.error?.let {
                    Text(
                        text = it,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        }
        Text(
            text = "关于与风险",
            style = MaterialTheme.typography.titleLarge,
        )
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = "驿转是非官方工具，与中国铁路 12306 无隶属关系。",
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    text = "时刻表由你选择的数据源提供，可能不准确，请以车站和" +
                        "12306 官方信息为准。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    text = "在线查询默认关闭；同意状态、数据源和导入数据都只保存在本机。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        BusyMessage(state.busyMessage, Modifier.fillMaxWidth())
    }
}

private fun dataStatusText(state: AppUiState): String = buildString {
    append(if (state.dataStatus.ready) "数据已就绪" else "尚未导入数据")
    state.dataStatus.serviceDate.takeIf { it.isNotEmpty() }?.let {
        append("\n服务日：").append(it)
    }
    state.dataStatus.dataVersion.takeIf { it.isNotEmpty() }?.let {
        append("\n数据版本：").append(it)
    }
    state.dataStatus.bundleId.takeIf { it.isNotEmpty() }?.let {
        append("\n数据包：").append(it)
    }
    state.dataStatus.fileCount.takeIf { it > 0 }?.let {
        append("\n文件数：").append(it).append(" 个")
    }
    state.dataStatus.importedAt.takeIf { it.isNotEmpty() }?.let {
        append("\n导入时间：").append(it)
    }
    state.dataStatus.lastCheckedAt.takeIf { it.isNotEmpty() }?.let {
        append("\n上次检查：").append(it)
    }
    state.dataStatus.error?.let {
        append("\n").append(it)
    }
}

private fun sourceStatusText(state: AppUiState): String {
    state.sourceStatus.error?.let { return it }
    if (!state.sourceStatus.configured) {
        return "未配置数据源。可以直接导入数据包，或粘贴 source.json 地址或内容。"
    }
    return buildString {
        append("已配置：").append(state.sourceStatus.summary)
        state.sourceStatus.url.takeIf { it.isNotEmpty() }?.let {
            append("\n").append(it)
        }
    }
}
