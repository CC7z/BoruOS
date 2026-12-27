package com.boruos.kopru

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.provider.OpenableColumns
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.MultipartBody
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSession
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

data class ArchiveItem(
    val id: String,
    val name: String,
    val kind: String,
    val sizeHuman: String,
    val direction: String,
)

object KopruSession {
    private const val PREFS_NAME = "boru_kopru_prefs"
    private const val KEY_AUTO_CLIPBOARD = "auto_clipboard_sync"
    private const val KEY_PINNED_FP = "pinned_tls_fingerprint"

    @Volatile var client: KopruClient? = null
    @Volatile var lastClipboardHash: String = ""
    @Volatile var lastClipboardText: String = ""

    fun getOrCreateClient(context: Context): KopruClient {
        val existing = client
        if (existing != null) return existing
        return synchronized(this) {
            client ?: KopruClient(context.applicationContext).also { client = it }
        }
    }

    fun isAutoClipboardEnabled(context: Context): Boolean {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        return prefs.getBoolean(KEY_AUTO_CLIPBOARD, true)
    }

    fun setAutoClipboardEnabled(context: Context, enabled: Boolean) {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        prefs.edit().putBoolean(KEY_AUTO_CLIPBOARD, enabled).apply()
    }

    fun getPinnedFingerprint(context: Context): String {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        return prefs.getString(KEY_PINNED_FP, "") ?: ""
    }

    fun setPinnedFingerprint(context: Context, fp: String) {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        prefs.edit().putString(KEY_PINNED_FP, fp).apply()
    }

    fun normalizeFingerprint(raw: String?): String? {
        if (raw == null) return null
        val cleaned = raw.trim().replace(":", "").replace(" ", "").uppercase()
        if (cleaned.length != 64) return null
        if (!cleaned.all { it in '0'..'9' || it in 'A'..'F' }) return null
        return cleaned
    }

    fun hexToBytes(hex64: String): ByteArray {
        val out = ByteArray(hex64.length / 2)
        for (i in out.indices) {
            val hi = Character.digit(hex64[i * 2], 16)
            val lo = Character.digit(hex64[i * 2 + 1], 16)
            out[i] = ((hi shl 4) or lo).toByte()
        }
        return out
    }

    fun sha256Bytes(data: ByteArray): ByteArray {
        return MessageDigest.getInstance("SHA-256").digest(data)
    }

    fun sha256Hex(text: String): String {
        val bytes = sha256Bytes(text.toByteArray(Charsets.UTF_8))
        return bytes.joinToString("") { "%02x".format(it) }
    }

    fun applyRemoteClipboard(context: Context, text: String, incomingHash: String = ""): Boolean {
        if (text.isEmpty() || !isAutoClipboardEnabled(context)) return false
        val digest = if (incomingHash.isNotBlank()) incomingHash else sha256Hex(text)
        if (digest == lastClipboardHash) return false
        lastClipboardHash = digest
        lastClipboardText = text
        val cm = context.applicationContext.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        cm?.setPrimaryClip(ClipData.newPlainText("BörüKöprü", text))
        return true
    }
}

class KopruClient(private val context: Context) {

    interface Listener {
        fun onConnectionChanged(connected: Boolean, statusMessage: String)
        fun onClipboardReceived(text: String)
        fun onClipboardSyncStateChanged(enabled: Boolean)
        fun onArchiveUpdated(items: List<ArchiveItem>)
        fun onRemoteDrawEvent(msg: JSONObject)
        fun onMdnsFound(host: String, port: Int, udpPort: Int)
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var http: OkHttpClient? = null

    @Volatile var host: String = ""
    @Volatile var httpPort: Int = 8765
    @Volatile var udpPort: Int = 8766
    @Volatile var pin: String = ""
    @Volatile var certFingerprint: String = ""
    @Volatile var connected: Boolean = false

    private var ws: WebSocket? = null
    private var udpSocket: DatagramSocket? = null
    private var udpAddr: InetAddress? = null
    private var nsdDiscoveryListener: NsdManager.DiscoveryListener? = null

    var listener: Listener? = null

    private fun buildPinnedHttpClient(expectedHost: String, normalizedFp: String): OkHttpClient {
        val expectedDigest = KopruSession.hexToBytes(normalizedFp)
        val trustManager = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<X509Certificate>?, authType: String?) {
                throw CertificateException("İstemci sertifikası desteklenmiyor")
            }

            override fun checkServerTrusted(chain: Array<X509Certificate>?, authType: String?) {
                if (chain == null || chain.isEmpty()) {
                    throw CertificateException("Sunucu TLS sertifikası boş")
                }
                val actualDigest = KopruSession.sha256Bytes(chain[0].encoded)
                if (!MessageDigest.isEqual(actualDigest, expectedDigest)) {
                    throw CertificateException("Sunucu TLS sertifika parmak izi QR ile eşleşmedi")
                }
            }

            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }

        val sslContext = SSLContext.getInstance("TLS").apply {
            init(null, arrayOf<TrustManager>(trustManager), SecureRandom())
        }

        val hostnameVerifier = HostnameVerifier { hostname, session: SSLSession ->
            if (!hostname.equals(expectedHost, ignoreCase = true)) {
                return@HostnameVerifier false
            }
            val peers = try {
                session.peerCertificates
            } catch (_: Exception) {
                null
            }
            if (peers == null || peers.isEmpty()) {
                return@HostnameVerifier false
            }
            val leaf = peers[0] as? X509Certificate ?: return@HostnameVerifier false
            val actualDigest = KopruSession.sha256Bytes(leaf.encoded)
            MessageDigest.isEqual(actualDigest, expectedDigest)
        }

        return OkHttpClient.Builder()
            .sslSocketFactory(sslContext.socketFactory, trustManager)
            .hostnameVerifier(hostnameVerifier)
            .pingInterval(15, TimeUnit.SECONDS)
            .connectTimeout(6, TimeUnit.SECONDS)
            .readTimeout(25, TimeUnit.SECONDS)
            .build()
    }

    fun connect(
        targetHost: String,
        targetHttpPort: Int,
        targetUdpPort: Int,
        targetPin: String,
        targetFingerprint: String = "",
    ) {
        disconnect()
        host = targetHost.trim()
        httpPort = targetHttpPort
        udpPort = targetUdpPort
        pin = targetPin.trim()

        if (host.isEmpty() || pin.isEmpty()) {
            listener?.onConnectionChanged(false, "IP ve PIN gerekli")
            return
        }

        // Fail-closed TLS pinning: refuse connection unless a valid 64-hex SHA-256 fingerprint is pinned.
        val normalizedFp = KopruSession.normalizeFingerprint(targetFingerprint)
        if (normalizedFp == null) {
            certFingerprint = ""
            http = null
            listener?.onConnectionChanged(false, "TLS parmak izi (fp) gerekli — QR ile eşleştirin")
            return
        }

        val pinnedClient = try {
            buildPinnedHttpClient(host, normalizedFp)
        } catch (e: Exception) {
            certFingerprint = ""
            http = null
            listener?.onConnectionChanged(false, "TLS başlatılamadı: ${e.message ?: "Hata"}")
            return
        }

        certFingerprint = normalizedFp
        http = pinnedClient
        KopruSession.setPinnedFingerprint(context, normalizedFp)

        scope.launch {
            try {
                udpAddr = InetAddress.getByName(host)
                udpSocket = DatagramSocket()
            } catch (_: Exception) {
            }
        }

        val wsUrl = "wss://$host:$httpPort/ws?pin=$pin"
        val req = Request.Builder()
            .url(wsUrl)
            .header("X-Boru-Pin", pin)
            .build()
        listener?.onConnectionChanged(false, "TLS bağlanıyor: $host:$httpPort...")

        ws = pinnedClient.newWebSocket(req, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                connected = true
                listener?.onConnectionChanged(true, "TLS Bağlı ($host:$httpPort)")
                fetchArchive()
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                try {
                    val obj = JSONObject(text)
                    when (obj.optString("type")) {
                        "paired" -> {
                            connected = obj.optBoolean("ok", true)
                            listener?.onConnectionChanged(connected, "TLS Eşleşti ($host)")
                            if (obj.has("auto_clipboard")) {
                                val remoteAuto = obj.optBoolean("auto_clipboard", true)
                                KopruSession.setAutoClipboardEnabled(context, remoteAuto)
                                listener?.onClipboardSyncStateChanged(remoteAuto)
                            }
                            val arr = obj.optJSONArray("archive")
                            if (arr != null) listener?.onArchiveUpdated(parseArchive(arr))
                        }
                        "clipboard" -> {
                            val clip = obj.optString("text", "")
                            val digest = obj.optString("sha256", "")
                            if (clip.isNotEmpty() && KopruSession.applyRemoteClipboard(context, clip, digest)) {
                                listener?.onClipboardReceived(clip)
                            }
                        }
                        "clipboard_sync_state" -> {
                            val remoteAuto = obj.optBoolean("enabled", true)
                            KopruSession.setAutoClipboardEnabled(context, remoteAuto)
                            listener?.onClipboardSyncStateChanged(remoteAuto)
                        }
                        "archive_update" -> fetchArchive()
                        "stroke_start", "stroke_point", "stroke_end", "hover", "clear", "undo" -> {
                            listener?.onRemoteDrawEvent(obj)
                        }
                        "error" -> {
                            listener?.onConnectionChanged(false, obj.optString("error", "Hata"))
                        }
                    }
                } catch (_: Exception) {
                }
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                connected = false
                listener?.onConnectionChanged(false, "TLS bağlantı kesildi: ${t.message ?: "Hata"}")
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                connected = false
                listener?.onConnectionChanged(false, "Bağlantı kapatıldı")
            }
        })
    }

    fun disconnect() {
        connected = false
        try {
            ws?.close(1000, "Kapatıldı")
        } catch (_: Exception) {
        }
        ws = null
        http = null
        try {
            udpSocket?.close()
        } catch (_: Exception) {
        }
        udpSocket = null
        udpAddr = null
        listener?.onConnectionChanged(false, "Bağlı değil")
    }

    fun sendWsJson(obj: JSONObject) {
        try {
            ws?.send(obj.toString())
        } catch (_: Exception) {
        }
    }

    fun sendUdpOrWs(obj: JSONObject) {
        val addr = udpAddr
        val sock = udpSocket
        if (addr != null && sock != null) {
            obj.put("pin", pin)
            val bytes = obj.toString().toByteArray(Charsets.UTF_8)
            scope.launch {
                try {
                    val pkt = DatagramPacket(bytes, bytes.size, addr, udpPort)
                    sock.send(pkt)
                } catch (_: Exception) {
                    sendWsJson(obj)
                }
            }
        } else {
            sendWsJson(obj)
        }
    }

    fun sendClipboard(text: String, sha256: String = KopruSession.sha256Hex(text)) {
        if (!connected || certFingerprint.isEmpty()) return
        if (!KopruSession.isAutoClipboardEnabled(context) || text.isEmpty()) return
        val obj = JSONObject()
            .put("type", "clipboard_set")
            .put("text", text)
            .put("sha256", sha256)
        sendWsJson(obj)
    }

    fun sendClipboardSyncToggle(enabled: Boolean) {
        if (!connected || certFingerprint.isEmpty()) return
        sendWsJson(JSONObject().put("type", "clipboard_sync_toggle").put("enabled", enabled))
    }

    fun fetchArchive() {
        val pinned = http ?: return
        if (host.isEmpty() || certFingerprint.isEmpty()) return
        scope.launch {
            try {
                val req = Request.Builder()
                    .url("https://$host:$httpPort/api/archive")
                    .header("X-Boru-Pin", pin)
                    .build()
                pinned.newCall(req).execute().use { resp ->
                    val body = resp.body?.string() ?: return@use
                    val obj = JSONObject(body)
                    val arr = obj.optJSONArray("items") ?: JSONArray()
                    listener?.onArchiveUpdated(parseArchive(arr))
                }
            } catch (_: Exception) {
            }
        }
    }

    fun uploadUri(resolver: ContentResolver, uri: Uri, onDone: (Boolean, String) -> Unit) {
        val pinned = http
        if (host.isEmpty() || pin.isEmpty() || certFingerprint.isEmpty() || pinned == null) {
            onDone(false, "Önce TLS ile PC'ye bağlanın")
            return
        }
        scope.launch {
            try {
                val name = queryFileName(resolver, uri) ?: "aktarim.bin"
                val mime = resolver.getType(uri) ?: "application/octet-stream"
                val bytes = resolver.openInputStream(uri)?.use { it.readBytes() }
                    ?: throw IllegalStateException("Dosya okunamadı")

                val body = MultipartBody.Builder()
                    .setType(MultipartBody.FORM)
                    .addFormDataPart("file", name, bytes.toRequestBody(mime.toMediaTypeOrNull()))
                    .build()

                val req = Request.Builder()
                    .url("https://$host:$httpPort/api/upload?pin=$pin")
                    .header("X-Boru-Pin", pin)
                    .post(body)
                    .build()

                pinned.newCall(req).execute().use { resp ->
                    if (resp.isSuccessful) {
                        fetchArchive()
                        onDone(true, "Gönderildi: $name")
                    } else {
                        onDone(false, "Yükleme hatası HTTPS ${resp.code}")
                    }
                }
            } catch (e: Exception) {
                onDone(false, "Aktarım hatası: ${e.message}")
            }
        }
    }

    private fun queryFileName(resolver: ContentResolver, uri: Uri): String? {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) return c.getString(idx)
            }
        }
        return uri.lastPathSegment
    }

    private fun parseArchive(arr: JSONArray): List<ArchiveItem> {
        val out = mutableListOf<ArchiveItem>()
        for (i in 0 until arr.length()) {
            val it = arr.optJSONObject(i) ?: continue
            out.add(
                ArchiveItem(
                    id = it.optString("id"),
                    name = it.optString("name"),
                    kind = it.optString("kind"),
                    sizeHuman = it.optString("size_human"),
                    direction = it.optString("direction"),
                )
            )
        }
        return out
    }

    @Suppress("DEPRECATION")
    fun startMdnsDiscovery() {
        stopMdnsDiscovery()
        val nsd = context.getSystemService(Context.NSD_SERVICE) as? NsdManager ?: return
        val dl = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) {}
            override fun onServiceFound(service: NsdServiceInfo) {
                if (service.serviceType.contains("_borukopru._tcp")) {
                    nsd.resolveService(service, object : NsdManager.ResolveListener {
                        override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {}
                        override fun onServiceResolved(resolved: NsdServiceInfo) {
                            val resolvedHost = resolved.host?.hostAddress ?: return
                            val resolvedPort = resolved.port
                            listener?.onMdnsFound(resolvedHost, resolvedPort, 8766)
                        }
                    })
                }
            }
            override fun onServiceLost(service: NsdServiceInfo) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
        }
        nsdDiscoveryListener = dl
        try {
            nsd.discoverServices("_borukopru._tcp.", NsdManager.PROTOCOL_DNS_SD, dl)
        } catch (_: Exception) {
        }
    }

    fun stopMdnsDiscovery() {
        val nsd = context.getSystemService(Context.NSD_SERVICE) as? NsdManager ?: return
        nsdDiscoveryListener?.let {
            try {
                nsd.stopServiceDiscovery(it)
            } catch (_: Exception) {
            }
        }
        nsdDiscoveryListener = null
    }
}
