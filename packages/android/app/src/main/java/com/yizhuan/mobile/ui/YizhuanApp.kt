package com.yizhuan.mobile.ui

import android.content.ClipboardManager
import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.yizhuan.mobile.state.AppScreen
import com.yizhuan.mobile.state.AppViewModel
import com.yizhuan.mobile.ui.search.StationPickerScreen

@Composable
fun YizhuanApp(viewModel: AppViewModel = viewModel()) {
    val state by viewModel.uiState.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val importLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocumentTree(),
    ) { uri ->
        uri?.let(viewModel::importDirectory)
    }
    val zipLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        uri?.let(viewModel::inspectPackageZip)
    }
    val pickZip = {
        zipLauncher.launch(arrayOf("application/zip", "application/octet-stream"))
    }
    val pasteSource = {
        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val text = clipboard.primaryClip
            ?.takeIf { it.itemCount > 0 }
            ?.getItemAt(0)
            ?.coerceToText(context)
            ?.toString()
            .orEmpty()
        viewModel.pasteSourceInput(text)
    }

    val picker = state.stationPicker
    if (picker.target != null) {
        Surface(
            modifier = Modifier.fillMaxSize(),
            color = MaterialTheme.colorScheme.background,
        ) {
            StationPickerScreen(
                picker = picker,
                onBack = viewModel::requestCloseStationPicker,
                onQueryChanged = viewModel::onStationQueryChanged,
                onSuggestionToggle = viewModel::onStationSuggestionClick,
                onStationToggle = viewModel::toggleStationCandidate,
                onToggleCity = viewModel::toggleCityExpanded,
                onRemoveCandidate = viewModel::removeStationCandidate,
                onClear = viewModel::clearStationCandidates,
                onComplete = viewModel::completeStationPicker,
                onCancelDiscard = viewModel::cancelDiscardStationPicker,
                onConfirmDiscard = viewModel::confirmDiscardStationPicker,
            )
        }
        return
    }

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            AppHeader(
                screen = state.screen,
                onOpenSettings = viewModel::openSettings,
                onLeaveSettings = viewModel::leaveSettings,
            )
        },
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .imePadding()
                .navigationBarsPadding(),
        ) {
            when (state.screen) {
                AppScreen.Loading -> LoadingScreen()
                AppScreen.Search -> SearchScreen(
                    state = state,
                    onImportZip = pickZip,
                    onImport = { importLauncher.launch(null) },
                    onSourceInputChanged = viewModel::onSourceInputChanged,
                    onPaste = pasteSource,
                    onConnect = {
                        focusManager.clearFocus()
                        viewModel.connectDataSource()
                    },
                    onOpenStationPicker = viewModel::openStationPicker,
                    onRemoveCandidate = viewModel::removeCandidate,
                    onSwapStations = viewModel::swapStations,
                    onDateChanged = viewModel::onDateChanged,
                    onOpenSearchOptions = viewModel::openSearchOptions,
                    onRecentQueryClick = viewModel::applyRecentQuery,
                    onSearch = viewModel::runSearch,
                    onRelaxTransfer = viewModel::relaxTransfer,
                    onQueryOnline = viewModel::queryOnline,
                    onVerifyOnline = viewModel::verifyOnline,
                    onCancelOnlineVerification = viewModel::cancelOnlineVerification,
                    onOpenSettings = viewModel::openSettings,
                )
                AppScreen.SearchOptions -> SearchOptionsScreen(
                    parameters = state.searchParameters,
                    enabled = !state.busy,
                    onChange = viewModel::setSearchParameters,
                    onReset = viewModel::resetSearchParameters,
                    onDone = viewModel::leaveSettings,
                )
                AppScreen.Settings -> SettingsScreen(
                    state = state,
                    onImportZip = pickZip,
                    onImport = { importLauncher.launch(null) },
                    onSourceInputChanged = viewModel::onSourceInputChanged,
                    onPaste = pasteSource,
                    onConnect = {
                        focusManager.clearFocus()
                        viewModel.connectDataSource()
                    },
                    onClearSource = viewModel::clearDataSource,
                    onUpdateSource = viewModel::updateFromSource,
                    onOnlineConsentChanged = viewModel::setOnlineConsent,
                    onDone = viewModel::leaveSettings,
                )
            }
        }
    }

    state.pendingZip?.let { pending ->
        AlertDialog(
            onDismissRequest = viewModel::cancelPendingZip,
            title = { Text("确认替换本机数据？") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("数据包：${pending.fileName}")
                    Text("服务日：${pending.serviceDate}")
                    Text("数据版本：${pending.dataVersion}")
                    Text("导入后会整体替换本机数据，旧数据不能恢复。")
                }
            },
            confirmButton = {
                TextButton(onClick = viewModel::confirmPendingZip) {
                    Text("导入")
                }
            },
            dismissButton = {
                TextButton(onClick = viewModel::cancelPendingZip) {
                    Text("取消")
                }
            },
        )
    }

    state.pendingSource?.let { pending ->
        AlertDialog(
            onDismissRequest = viewModel::cancelPendingSource,
            title = { Text("确认数据来源") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        if (pending.hosts.isEmpty()) {
                            "来源：未识别主机"
                        } else {
                            "来源：${pending.hosts.joinToString("、")}"
                        },
                    )
                    pending.summary.takeIf { it.isNotBlank() }?.let {
                        Text("数据：$it")
                    }
                    Text("来源由你选择，应用不担保该来源的数据许可或正确性。")
                }
            },
            confirmButton = {
                TextButton(onClick = viewModel::confirmPendingSource) {
                    Text("信任并导入")
                }
            },
            dismissButton = {
                TextButton(onClick = viewModel::cancelPendingSource) {
                    Text("取消")
                }
            },
        )
    }

    if (state.showWelcome) {
        AlertDialog(
            onDismissRequest = viewModel::dismissWelcome,
            title = { Text("使用前说明") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("驿转是非官方工具，与中国铁路 12306 无隶属关系。")
                    Text("应用不内置时刻表，数据由你选择的来源提供，可能不准确。")
                    Text("在线余票查询默认关闭，可在设置中单独开启。")
                }
            },
            confirmButton = {
                TextButton(onClick = viewModel::dismissWelcome) {
                    Text("继续")
                }
            },
        )
    }
}

@Composable
private fun AppHeader(
    screen: AppScreen,
    onOpenSettings: () -> Unit,
    onLeaveSettings: () -> Unit,
) {
    Surface(shadowElevation = 2.dp) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .heightIn(min = 56.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "驿转",
                style = MaterialTheme.typography.headlineSmall,
                modifier = Modifier
                    .weight(1f)
                    .padding(start = 8.dp),
            )
            when (screen) {
                AppScreen.Loading -> Unit
                AppScreen.Settings, AppScreen.SearchOptions -> TextButton(
                    onClick = onLeaveSettings,
                ) {
                    Text("返回")
                }
                else -> TextButton(onClick = onOpenSettings) {
                    Text("设置")
                }
            }
        }
    }
}

@Composable
private fun LoadingScreen() {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        CircularProgressIndicator()
        Text(
            text = "正在读取数据状态…",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 14.dp),
        )
    }
}
