package com.boruos.kopru

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

class ClipboardSyncService : Service() {

    private var clipboardManager: ClipboardManager? = null
    private val clipListener = ClipboardManager.OnPrimaryClipChangedListener {
        handleLocalClipboardChange()
    }

    override fun onCreate() {
        super.onCreate()
        clipboardManager = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        clipboardManager?.addPrimaryClipChangedListener(clipListener)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!KopruSession.isAutoClipboardEnabled(this)) {
            stopSelf()
            return START_NOT_STICKY
        }
        createNotificationChannel()
        val notification = buildNotification()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        return START_STICKY
    }

    override fun onDestroy() {
        clipboardManager?.removePrimaryClipChangedListener(clipListener)
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun handleLocalClipboardChange() {
        if (!KopruSession.isAutoClipboardEnabled(this)) return
        val cm = clipboardManager ?: return
        val clip = cm.primaryClip ?: return
        if (clip.itemCount <= 0) return
        val text = clip.getItemAt(0).coerceToText(this)?.toString() ?: return
        if (text.isEmpty()) return

        val digest = KopruSession.sha256Hex(text)
        if (digest == KopruSession.lastClipboardHash) return

        val activeClient = KopruSession.client ?: return
        if (!activeClient.connected || KopruSession.normalizeFingerprint(activeClient.certFingerprint) == null) {
            return
        }

        KopruSession.lastClipboardHash = digest
        KopruSession.lastClipboardText = text
        activeClient.sendClipboard(text, digest)
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java) ?: return
            val ch = NotificationChannel(
                CHANNEL_ID,
                "BörüKöprü Otomatik Pano",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "PC ve Android arasında TLS + SHA-256 korumalı canlı pano eşitlemesi"
                setShowBadge(false)
            }
            nm.createNotificationChannel(ch)
        }
    }

    private fun buildNotification(): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle("BörüKöprü Otomatik Pano Açık (TLS)")
            .setContentText("Kopyalanan metinler şifreli olarak PC BörüDrop ile eşitleniyor")
            .setSmallIcon(R.mipmap.ic_launcher)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "boru_kopru_clipboard_sync"
        private const val NOTIFICATION_ID = 4010
    }
}
