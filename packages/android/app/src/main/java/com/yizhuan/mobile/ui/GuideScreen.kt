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
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.yizhuan.mobile.state.AppUiState

@Composable
fun GuideScreen(
    state: AppUiState,
    onImportZip: () -> Unit,
    onImport: () -> Unit,
    onSourceInputChanged: (String) -> Unit,
    onPaste: () -> Unit,
    onConnect: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        Text(
            text = "先准备数据",
            style = MaterialTheme.typography.headlineMedium,
        )
        Text(
            text = "驿转不内置时刻表。导入服务端生成的数据包后，就可以离线查询中转换乘。",
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        Card {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    text = "导入数据包",
                    style = MaterialTheme.typography.titleMedium,
                )
                Text(
                    text = "选择 .zip 完整数据包，导入前会显示服务日和替换确认。",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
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
            }
        }

        Card {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    text = "连接数据源",
                    style = MaterialTheme.typography.titleMedium,
                )
                Text(
                    text = "粘贴维护者给的 source.json 地址或完整文本，一次完成校验、保存和首次导入。",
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
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("sourceInput"),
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
                        modifier = Modifier
                            .weight(1f)
                            .testTag("connect"),
                    ) {
                        Text("连接并导入")
                    }
                }
                StatusMessage(state.sourceMessage)
            }
        }

        BusyMessage(state.busyMessage, Modifier.fillMaxWidth())
        StatusMessage(state.importMessage, Modifier.fillMaxWidth())
        state.dataStatus.error?.let {
            Text(
                text = it,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
            )
        }
    }
}
