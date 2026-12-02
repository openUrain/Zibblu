package com.zibblu.android

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.provider.DocumentsContract
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.annotation.Keep
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg class LayoutArgs { var backEnabled: Boolean? = null }
@InvokeArg class UriArgs { lateinit var uri: String }
@InvokeArg class ShareArgs { lateinit var path: String }
@InvokeArg class TextArgs { lateinit var text: String }

@Keep
@TauriPlugin
class ZibbluPlugin(activity: Activity) : Plugin(activity) {
    private val host = activity as MainActivity

    override fun load(webView: WebView) { host.mainWebView = webView }

    @Command fun layout(invoke: Invoke) {
        val args = invoke.parseArgs(LayoutArgs::class.java)
        host.runOnUiThread {
            args.backEnabled?.let { host.webBack.isEnabled = it }
            invoke.resolve()
        }
    }

    @Command fun lan(invoke: Invoke) {
        host.runOnUiThread {
            try {
                val network = host.lanInterface()
                invoke.resolve(JSObject().put("name", network?.first).put("handle", network?.second))
            }
            catch (_: Exception) { invoke.reject("Local network unavailable") }
        }
    }

    @Command fun stopLan(invoke: Invoke) {
        host.runOnUiThread {
            host.stopLan()
            invoke.resolve()
        }
    }

    @Command fun fileName(invoke: Invoke) {
        try {
            val uri = Uri.parse(invoke.parseArgs(UriArgs::class.java).uri)
            val name = host.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
            invoke.resolve(JSObject().put("name", name))
        } catch (_: Exception) { invoke.reject("Could not read the selected file name") }
    }

    @Command fun shareFile(invoke: Invoke) {
        try {
            val file = File(invoke.parseArgs(ShareArgs::class.java).path)
            val uri = FileProvider.getUriForFile(host, "${host.packageName}.fileprovider", file)
            val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
            host.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply {
                this.type = type
                putExtra(Intent.EXTRA_STREAM, uri)
                clipData = ClipData.newRawUri(file.name, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }, null))
            invoke.resolve()
        } catch (_: Exception) { invoke.reject("Could not share the saved file") }
    }

    @Command fun discardDocument(invoke: Invoke) {
        try {
            val uri = Uri.parse(invoke.parseArgs(UriArgs::class.java).uri)
            DocumentsContract.deleteDocument(host.contentResolver, uri)
            invoke.resolve()
        } catch (_: Exception) { invoke.reject("Could not remove the partial export") }
    }

    @Command fun copyText(invoke: Invoke) {
        val text = invoke.parseArgs(TextArgs::class.java).text
        host.runOnUiThread {
            host.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Zibblu", text))
            invoke.resolve()
        }
    }
}
