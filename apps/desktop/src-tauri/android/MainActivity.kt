package com.zibblu.android

import android.os.Build
import android.os.Bundle
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import android.view.View
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
    var mainWebView: WebView? = null
    @Volatile var foreground = false
        private set
    private var multicast: WifiManager.MulticastLock? = null
    val webBack = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() = emit("zibblu-android-back")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        onBackPressedDispatcher.addCallback(this, webBack)
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(false)
        val content = findViewById<View>(android.R.id.content)
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
            view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, keyboard.bottom))
            val visible = insets.isVisible(WindowInsetsCompat.Type.ime())
            mainWebView?.evaluateJavascript("document.documentElement.classList.toggle('mobile-keyboard', $visible)", null)
            WindowInsetsCompat.CONSUMED
        }
    }

    override fun onResume() {
        super.onResume()
        foreground = true
        if (Build.VERSION.SDK_INT < 33) window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        emit("zibblu-android-resume")
    }

    override fun onPause() {
        foreground = false
        stopLan()
        if (Build.VERSION.SDK_INT < 33) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        emit("zibblu-android-pause")
        super.onPause()
    }

    fun lanInterface(): Pair<String, Long>? {
        val connectivity = getSystemService(ConnectivityManager::class.java)
        val network = connectivity.activeNetwork
        val caps = connectivity.getNetworkCapabilities(network)
        val wifi = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        val ethernet = caps?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true
        val allowed = foreground && (wifi || ethernet) && caps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) != true
        val name = if (allowed) connectivity.getLinkProperties(network)?.interfaceName else null
        if (name != null && wifi) {
            if (multicast == null) {
                multicast = applicationContext.getSystemService(WifiManager::class.java)
                    .createMulticastLock("zibblu-discovery").apply { setReferenceCounted(false); acquire() }
            }
        } else stopLan()
        return if (name != null && network != null) name to network.networkHandle else null
    }

    fun stopLan() {
        multicast?.release()
        multicast = null
    }

    private fun emit(event: String) {
        mainWebView?.evaluateJavascript("window.dispatchEvent(new Event('$event'))", null)
    }
}
