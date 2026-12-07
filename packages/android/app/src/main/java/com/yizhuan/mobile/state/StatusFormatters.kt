package com.yizhuan.mobile.state

import android.app.Application
import android.net.Uri
import android.provider.OpenableColumns
import org.json.JSONObject
import uniffi.train_ffi.TrainFfi

internal fun readDataStatus(ffi: TrainFfi): DataStatusUi = try {
    val status = JSONObject(ffi.dataStatus())
    DataStatusUi(
        ready = status.optBoolean("ready"),
        serviceDate = status.optString("serviceDate"),
        dataVersion = status.optString("dataVersion"),
        bundleId = status.optString("bundleId"),
        fileCount = status.optInt("fileCount"),
        importedAt = status.optString("importedAt"),
        lastCheckedAt = status.optString("lastCheckedAt"),
    )
} catch (error: Exception) {
    DataStatusUi(error = "无法读取数据状态：${errorText(error)}")
}

internal fun readSourceStatus(ffi: TrainFfi): SourceStatusUi = try {
    val status = JSONObject(ffi.dataSourceStatus())
    SourceStatusUi(
        configured = status.optBoolean("configured"),
        summary = status.optString("summary"),
        url = status.optString("url"),
    )
} catch (error: Exception) {
    SourceStatusUi(error = "无法读取数据源设置：${errorText(error)}")
}

internal fun readOnlineConsent(ffi: TrainFfi): OnlineConsentUi = try {
    parseOnlineConsent(ffi.onlineConsentStatus())
} catch (error: Exception) {
    OnlineConsentUi(error = "无法读取在线查询设置：${errorText(error)}")
}

internal fun parseOnlineConsent(raw: String): OnlineConsentUi {
    val status = JSONObject(raw)
    return OnlineConsentUi(
        enabled = status.optBoolean("enabled"),
        message = status.optString("message"),
    )
}

internal fun summaryText(prefix: String, summary: JSONObject): String = buildString {
    append(prefix)
    summary.optString("serviceDate").takeIf { it.isNotEmpty() }?.let {
        append("\n服务日：").append(it)
    }
    summary.optString("dataVersion").takeIf { it.isNotEmpty() }?.let {
        append("\n数据版本：").append(it)
    }
}

internal fun displayName(application: Application, uri: Uri): String = try {
    application.contentResolver.query(
        uri,
        arrayOf(OpenableColumns.DISPLAY_NAME),
        null,
        null,
        null,
    )?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0) else null
    } ?: uri.lastPathSegment ?: "数据包.zip"
} catch (_: Exception) {
    uri.lastPathSegment ?: "数据包.zip"
}

internal fun errorText(error: Throwable): String =
    error.message ?: error.javaClass.simpleName
