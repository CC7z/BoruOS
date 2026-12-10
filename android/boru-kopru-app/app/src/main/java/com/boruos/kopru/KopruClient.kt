package com.boruos.kopru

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
import java.util.concurrent.TimeUnit

data class ArchiveItem(
    val id: String,
    val name: String,
    val kind: String,
    val sizeHuman: String,
    val direction: String,
)

class KopruClient(private val context: Context) {

    interface Listener {
        fun onConnectionChanged(connected: Boolean, statusMessage: String)
        fun onClipboardReceived(text: String)
        fun onArchiveUpdated(items: List<ArchiveItem>)
        fun onRemoteDrawEvent(msg: JSONObject)
        fun onMdnsFound(host: String, port: Int, udpPort: Int)
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val http = OkHttpClient.Builder()
        .pingInterval(15, TimeUnit.SECONDS)
        .connectTimeout(6, TimeUnit.SECONDS)
        .readTimeout(25, TimeUnit.SECONDS)
        .build()

    @Volatile var host: String = ""
    @Volatile var httpPort: Int = 8765
    @Volatile var udpPort: Int = 8766
    @Volatile var pin: String = ""
    @Volatile var connected: Boolean = false

    private var ws: WebSocket? = null
    private var udpSocket: DatagramSocket? = null
    private var udpAddr: InetAddress? = null
    private var nsdDiscoveryListener: NsdManager.DiscoveryListener? = null

    var listener: Listener? = null

    fun connect(targetHost: String, targetHttpPort: Int, targetUdpPort: Int, targetPin: String) {
        disconnect()
        host = targetHost.trim()
        httpPort = targetHttpPort
        udpPort = targetUdpPort
        pin = targetPin.trim()

        if (host.isEmpty() || pin.isEmpty()) {
            listener?.onConnectionChanged(false, "IP ve PIN gerekli")
            return
        }

        scope.launch {
            try {
                udpAddr = InetAddress.getByName(host)
                udpSocket = DatagramSocket()
            } catch (_: Exception) {
            }
        }

        val wsUrl = "ws://$host:$httpPort/ws?pin=$pin"
        val req = Request.Builder().url(wsUrl).build()
        listener?.onConnectionChanged(false, "Bağlanıyor: $host:$httpPort...")

        ws = http.newWebSocket(req, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                connected = true
                listener?.onConnectionChanged(true, "Bağlı ($host:$httpPort)")
                fetchArchive()
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                try {
                    val obj = JSONObject(text)
                    when (obj.optString("type")) {
                        "paired" -> {
                            connected = obj.optBoolean("ok", true)
                            listener?.onConnectionChanged(connected, "Eşleşti ($host)")
                            val arr = obj.optJSONArray("archive")
                            if (arr != null) listener?.onArchiveUpdated(parseArchive(arr))
                        }
                        "clipboard" -> {
                            val clip = obj.optString("text", "")
                            if (clip.isNotEmpty()) listener?.onClipboardReceived(clip)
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
                listener?.onConnectionChanged(false, "Bağlantı kesildi: ${t.message ?: "Hata"}")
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

    fun sendClipboard(text: String) {
        val obj = JSONObject().put("type", "clipboard_set").put("text", text)
        sendWsJson(obj)
    }

    fun requestClipboard() {
        sendWsJson(JSONObject().put("type", "clipboard_get"))
    }

    fun fetchArchive() {
        if (host.isEmpty()) return
        scope.launch {
            try {
                val req = Request.Builder().url("http://$host:$httpPort/api/archive").build()
                http.newCall(req).execute().use { resp ->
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
        if (host.isEmpty() || pin.isEmpty()) {
            onDone(false, "Önce PC'ye bağlanın")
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
                    .url("http://$host:$httpPort/api/upload?pin=$pin")
                    .post(body)
                    .build()

                http.newCall(req).execute().use { resp ->
                    if (resp.isSuccessful) {
                        fetchArchive()
                        onDone(true, "Gönderildi: $name")
                    } else {
                        onDone(false, "Yükleme hatası HTTP ${resp.code}")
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
