package com.yizhuan.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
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
fun SourceSetupCard(
    state: AppUiState,
    onImportZip: () -> Unit,
    onImport: () -> Unit,
    onSourceInputChanged: (String) -> Unit,
    onPaste: () -> Unit,
    onConnect: () -> Unit,
) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = "配置数据源",
                style = MaterialTheme.typography.titleMedium,
            )
            Text(
                text = "粘贴 source.json 地址或完整内容，导入后即可离线查询。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                value = state.sourceInput,
                onValueChange = onSourceInputChanged,
                enabled = !state.busy,
                minLines = 2,
                maxLines = 6,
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
            TextButton(
                onClick = onImportZip,
                enabled = !state.busy,
            ) {
                Text("离线数据包（可选）：选择 .zip")
            }
            TextButton(
                onClick = onImport,
                enabled = !state.busy,
            ) {
                Text("或从目录导入（备选）")
            }
        }
    }
}
