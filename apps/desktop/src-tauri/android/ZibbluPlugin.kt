package com.zibblu.android

import android.app.Activity
import android.content.ActivityNotFoundException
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
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg class AccountLinkReceiverArgs {
    lateinit var handler: Channel
}
@InvokeArg class LayoutArgs {
    var backEnabled: Boolean? = null
}
@InvokeArg class UriArgs {
    lateinit var uri: String
}
@InvokeArg class FileArgs {
    lateinit var path: String
}
@InvokeArg class TextArgs {
    lateinit var text: String
}

@Keep
@TauriPlugin
class ZibbluPlugin(activity: Activity) : Plugin(activity) {
    private val host = activity as MainActivity

    private var accountLinkReceiver: Channel? = null

    override fun load(webView: WebView) { host.mainWebView = webView }

    @Command fun setAccountLinkReceiver(invoke: Invoke) {
        val args = invoke.parseArgs(AccountLinkReceiverArgs::class.java)
        host.runOnUiThread {
            accountLinkReceiver = args.handler
            invoke.resolve()
        }
    }

    override fun onNewIntent(intent: Intent) {
        if (intent.action != Intent.ACTION_VIEW) return
        val url = intent.data ?: return
        if (url.scheme == "https" && url.encodedAuthority == "zibblu-api.openurain.com" &&
            url.encodedPath == "/openurain/callback/android" && url.fragment == null) {
            val value = url.toString()
            if (value.length <= 8192) accountLinkReceiver?.sendObject(value)
        }
    }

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

    private fun fileUri(file: File): Uri =
        FileProvider.getUriForFile(host, host.packageName + ".fileprovider", file)

    @Command fun shareFile(invoke: Invoke) {
        try {
            val file = File(invoke.parseArgs(FileArgs::class.java).path)
            val uri = fileUri(file)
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

    @Command fun openFile(invoke: Invoke) {
        host.runOnUiThread {
            try {
                val file = File(invoke.parseArgs(FileArgs::class.java).path)
                require(file.isFile && file.canRead())
                val mimeType = viewerType(file)
                if (mimeType == null) {
                    invoke.resolve(JSObject().put("opened", false))
                    return@runOnUiThread
                }
                host.startActivity(Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(fileUri(file), mimeType)
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                })
                invoke.resolve(JSObject().put("opened", true))
            } catch (_: ActivityNotFoundException) {
                invoke.resolve(JSObject().put("opened", false))
            } catch (_: Exception) { invoke.reject("Could not open the saved file. Try again.") }
        }
    }

    // ACTION_VIEW may launch an installer or interpreter. Only request viewers for passive formats.
    private fun viewerType(file: File): String? {
        val extension = file.extension.lowercase()
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
            ?: return if (extension in setOf("md", "log")) "text/plain" else null
        return when {
            type.startsWith("audio/") || type.startsWith("video/") -> type
            type.startsWith("image/") && type != "image/svg+xml" -> type
            type.startsWith("application/vnd.openxmlformats-officedocument.") ||
                type.startsWith("application/vnd.oasis.opendocument.") -> type
            else -> when (type) {
                "text/plain", "text/csv", "text/markdown", "text/tab-separated-values",
                "application/pdf", "application/msword", "application/vnd.ms-excel",
                "application/vnd.ms-powerpoint", "application/rtf", "application/epub+zip",
                "application/json", "application/zip", "application/gzip", "application/x-tar",
                "application/x-7z-compressed", "application/vnd.rar", "application/x-rar-compressed" -> type
                else -> null
            }
        }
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
