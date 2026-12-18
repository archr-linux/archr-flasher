package com.archr.flasher

import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.activity.addCallback
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val content = findViewById<View>(android.R.id.content)
        content.setBackgroundColor(0xff0a0a0a.toInt())
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            val edges = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(edges.left, edges.top, edges.right, edges.bottom)
            WindowInsetsCompat.CONSUMED
        }
        androidx.core.view.WindowCompat.getInsetsController(window, content).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        // Invalidate cached resources on upgrade, preserving Web Storage and app files.
        val prefs = getSharedPreferences("frontend", MODE_PRIVATE)
        if (prefs.getInt("versionCode", -1) != BuildConfig.VERSION_CODE) {
            webView.clearCache(true)
            prefs.edit().putInt("versionCode", BuildConfig.VERSION_CODE).apply()
        }
        onBackPressedDispatcher.addCallback(this) {
            webView.evaluateJavascript("window.goBack?.()") { if (it != "true") finish() }
        }
    }
}
