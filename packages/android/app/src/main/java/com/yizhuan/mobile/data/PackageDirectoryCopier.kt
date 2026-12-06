package com.yizhuan.mobile.data

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import java.io.File

object PackageDirectoryCopier {
    fun copyTree(contentResolver: ContentResolver, treeUri: Uri, target: File) {
        target.mkdirs()
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        copyChildren(contentResolver, treeUri, rootId, target)
    }

    private fun copyChildren(
        contentResolver: ContentResolver,
        treeUri: Uri,
        parentId: String,
        target: File,
    ) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val cursor = contentResolver.query(childrenUri, projection, null, null, null)
            ?: error("无法读取所选目录")
        val targetRoot = target.canonicalFile
        cursor.use {
            while (it.moveToNext()) {
                val documentId = it.getString(0)
                val name = it.getString(1) ?: continue
                val mime = it.getString(2)
                val child = File(target, name)
                if (!child.canonicalPath.startsWith(targetRoot.path + File.separator)) {
                    error("数据包包含不安全文件名：$name")
                }
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    child.mkdirs()
                    copyChildren(contentResolver, treeUri, documentId, child)
                } else {
                    val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, documentId)
                    val input = contentResolver.openInputStream(uri)
                        ?: error("无法读取文件：$name")
                    input.use { source ->
                        child.outputStream().use { output -> source.copyTo(output) }
                    }
                }
            }
        }
    }
}
