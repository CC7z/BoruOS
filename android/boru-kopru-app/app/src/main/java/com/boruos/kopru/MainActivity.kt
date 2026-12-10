package com.boruos.kopru

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import org.json.JSONObject

class MainActivity : AppCompatActivity(), KopruClient.Listener {

    private lateinit var client: KopruClient
    private var palette: BoruPalette = ThemePalette.Light

    private lateinit var rootLayout: LinearLayout
    private lateinit var statusBar: LinearLayout
    private lateinit var statusLabel: TextView
    private lateinit var tabBar: LinearLayout
    private lateinit var contentFrame: FrameLayout

    private lateinit var hostInput: EditText
    private lateinit var portInput: EditText
    private lateinit var pinInput: EditText
    private lateinit var clipInput: EditText
    private lateinit var archiveContainer: LinearLayout

    private lateinit var stylusView: StylusTouchpadView
    private lateinit var gamepadView: GamepadGyroView

    private val tabButtons = mutableListOf<Button>()
    private val tabContainers = mutableListOf<View>()
    private var activeTab = 0

    private val qrLauncher = registerForActivityResult(ScanContract()) { result ->
        val raw = result.contents ?: return@registerForActivityResult
        applyPairingUri(raw)
    }

    private val filePickerLauncher = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        for (uri in uris) {
            client.uploadUri(contentResolver, uri) { ok, msg ->
                runOnUiThread {
                    Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        client = KopruClient(applicationContext).apply { listener = this@MainActivity }
        buildUi()
        intent?.data?.toString()?.let { applyPairingUri(it) }
    }

    override fun onResume() {
        super.onResume()
        gamepadView.startSensors()
    }

    override fun onPause() {
        super.onPause()
        gamepadView.stopSensors()
    }

    override fun onDestroy() {
        super.onDestroy()
        client.stopMdnsDiscovery()
        client.disconnect()
    }

    private fun dp(v: Int): Int = ThemePalette.dp(this, v)

    private fun buildUi() {
        rootLayout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(palette.canvas)
        }

        // Boru OS 20dp-inspired flat header strip + circular control dots
        statusBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(12), dp(8), dp(12), dp(8))
            background = ThemePalette.makeFlatBox(this@MainActivity, palette.surface, palette.border, 0, 1)
        }
        val titleTv = TextView(this).apply {
            text = "BörüKöprü"
            textSize = 15f
            setTextColor(palette.text)
            setTypeface(null, android.graphics.Typeface.BOLD)
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        }
        statusLabel = TextView(this).apply {
            text = "Bağlı değil"
            textSize = 12f
            setTextColor(palette.muted)
            setPadding(0, 0, dp(10), 0)
        }
        val themeBtn = Button(this).apply {
            text = "Tema"
            setOnClickListener {
                palette = if (palette.isDark) ThemePalette.Light else ThemePalette.Dark
                rebuildColors()
            }
        }
        ThemePalette.styleFlatButton(themeBtn, this, palette, "default")

        val dots = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), 0, 0, 0)
        }
        for (c in listOf(ThemePalette.CTRL_MIN, ThemePalette.CTRL_MAX, ThemePalette.CTRL_CLOSE)) {
            val dot = View(this).apply {
                background = ThemePalette.makeCircle(c)
                layoutParams = LinearLayout.LayoutParams(dp(12), dp(12)).apply {
                    marginStart = dp(4)
                }
            }
            dots.addView(dot)
        }
        statusBar.addView(titleTv)
        statusBar.addView(statusLabel)
        statusBar.addView(themeBtn)
        statusBar.addView(dots)
        rootLayout.addView(statusBar)

        // 4 Module Navigation Tabs
        tabBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(8), dp(6), dp(8), dp(6))
            setBackgroundColor(palette.surface)
        }
        tabButtons.clear()
        val titles = listOf("Eşleştir", "Pano/Arşiv", "S Pen/Çizim", "Direksiyon")
        for ((idx, t) in titles.withIndex()) {
            val b = Button(this).apply {
                text = t
                layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginStart = dp(2)
                    marginEnd = dp(2)
                }
                setOnClickListener { selectTab(idx) }
            }
            tabButtons.add(b)
            tabBar.addView(b)
        }
        rootLayout.addView(tabBar)

        contentFrame = FrameLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f)
        }
        tabContainers.clear()
        tabContainers.add(buildPairTab())
        tabContainers.add(buildSyncTab())
        tabContainers.add(buildStylusTab())
        tabContainers.add(buildGamepadTab())
        for (v in tabContainers) contentFrame.addView(v)
        rootLayout.addView(contentFrame)

        setContentView(rootLayout)
        selectTab(0)
        rebuildColors()
    }

    private fun buildPairTab(): View {
        val sc = ScrollView(this)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(14)
            setPadding(p, p, p, p)
        }
        val card = ThemePalette.makeCard(this, palette)
        hostInput = EditText(this).apply { hint = "PC IP Adresi (örn: 192.168.1.25)" }
        portInput = EditText(this).apply {
            hint = "Port (8765)"
            setText("8765")
        }
        pinInput = EditText(this).apply { hint = "6 Haneli PIN" }

        val btnRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(10), 0, 0)
        }
        val btnQr = Button(this).apply {
            text = "QR Tara"
            setOnClickListener {
                val opts = ScanOptions().apply {
                    setPrompt("PC'deki BörüKöprü QR Kodunu Tarayın")
                    setBeepEnabled(false)
                    setOrientationLocked(false)
                }
                qrLauncher.launch(opts)
            }
        }
        val btnMdns = Button(this).apply {
            text = "Wi-Fi'da Ara (mDNS)"
            setOnClickListener {
                client.startMdnsDiscovery()
                Toast.makeText(this@MainActivity, "BörüKöprü mDNS aranıyor...", Toast.LENGTH_SHORT).show()
            }
        }
        val btnConn = Button(this).apply {
            text = "Bağlan"
            setOnClickListener {
                val p = portInput.text.toString().toIntOrNull() ?: 8765
                client.connect(hostInput.text.toString(), p, 8766, pinInput.text.toString())
            }
        }
        ThemePalette.styleFlatButton(btnQr, this, palette, "default")
        ThemePalette.styleFlatButton(btnMdns, this, palette, "ok")
        ThemePalette.styleFlatButton(btnConn, this, palette, "primary")
        btnRow.addView(btnQr)
        btnRow.addView(btnMdns)
        btnRow.addView(btnConn)

        card.addView(hostInput)
        card.addView(portInput)
        card.addView(pinInput)
        card.addView(btnRow)
        col.addView(card)
        sc.addView(col)
        return sc
    }

    private fun buildSyncTab(): View {
        val sc = ScrollView(this)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(14)
            setPadding(p, p, p, p)
        }
        val clipCard = ThemePalette.makeCard(this, palette)
        clipInput = EditText(this).apply { hint = "PC panosuna gönderilecek metin..." }
        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val bSendClip = Button(this).apply {
            text = "Panoya Gönder"
            setOnClickListener {
                val t = clipInput.text.toString()
                if (t.isNotEmpty()) client.sendClipboard(t)
            }
        }
        val bPullClip = Button(this).apply {
            text = "PC Panosunu Al"
            setOnClickListener { client.requestClipboard() }
        }
        val bSendFiles = Button(this).apply {
            text = "Foto/Dosya Gönder"
            setOnClickListener { filePickerLauncher.launch(arrayOf("*/*")) }
        }
        ThemePalette.styleFlatButton(bSendClip, this, palette, "primary")
        ThemePalette.styleFlatButton(bPullClip, this, palette, "default")
        ThemePalette.styleFlatButton(bSendFiles, this, palette, "ok")
        row.addView(bSendClip)
        row.addView(bPullClip)
        row.addView(bSendFiles)
        clipCard.addView(clipInput)
        clipCard.addView(row)
        col.addView(clipCard)

        archiveContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(12), 0, 0)
        }
        col.addView(archiveContainer)
        sc.addView(col)
        return sc
    }

    private fun buildStylusTab(): View {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }
        val bMode = Button(this).apply {
            text = "Mod: S Pen Çizim"
            setOnClickListener {
                stylusView.touchpadMode = !stylusView.touchpadMode
                text = if (stylusView.touchpadMode) "Mod: Touchpad" else "Mod: S Pen Çizim"
            }
        }
        val bErase = Button(this).apply {
            text = "Silgi"
            setOnClickListener {
                stylusView.forceEraser = !stylusView.forceEraser
                text = if (stylusView.forceEraser) "Silgi (Açık)" else "Silgi"
            }
        }
        val bUndo = Button(this).apply {
            text = "Geri Al"
            setOnClickListener { stylusView.undo(true) }
        }
        val bClr = Button(this).apply {
            text = "Temizle"
            setOnClickListener { stylusView.clearAll(true) }
        }
        for (b in listOf(bMode, bErase, bUndo, bClr)) {
            ThemePalette.styleFlatButton(b, this, palette, if (b == bMode) "primary" else "default")
            bar.addView(b)
        }
        stylusView = StylusTouchpadView(this, client).apply {
            layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f)
        }
        col.addView(bar)
        col.addView(stylusView)
        return col
    }

    private fun buildGamepadTab(): View {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }
        val bMode = Button(this).apply {
            text = "Mod: Yarış Direksiyonu"
            setOnClickListener {
                gamepadView.racingWheelMode = !gamepadView.racingWheelMode
                text = if (gamepadView.racingWheelMode) "Mod: Yarış Direksiyonu" else "Mod: Gamepad"
            }
        }
        val bCal = Button(this).apply {
            text = "Merkezi Sıfırla"
            setOnClickListener {
                gamepadView.calibrateCenter()
                Toast.makeText(this@MainActivity, "Direksiyon merkezi sıfırlandı", Toast.LENGTH_SHORT).show()
            }
        }
        ThemePalette.styleFlatButton(bMode, this, palette, "primary")
        ThemePalette.styleFlatButton(bCal, this, palette, "ok")
        bar.addView(bMode)
        bar.addView(bCal)

        gamepadView = GamepadGyroView(this, client).apply {
            layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f)
        }
        col.addView(bar)
        col.addView(gamepadView)
        return col
    }

    private fun selectTab(idx: Int) {
        activeTab = idx
        for ((i, v) in tabContainers.withIndex()) {
            v.visibility = if (i == idx) View.VISIBLE else View.GONE
        }
        for ((i, b) in tabButtons.withIndex()) {
            ThemePalette.styleFlatButton(b, this, palette, if (i == idx) "primary" else "default")
        }
    }

    private fun rebuildColors() {
        rootLayout.setBackgroundColor(palette.canvas)
        statusBar.background = ThemePalette.makeFlatBox(this, palette.surface, palette.border, 0, 1)
        tabBar.setBackgroundColor(palette.surface)
        stylusView.palette = palette
        gamepadView.palette = palette
        selectTab(activeTab)
    }

    private fun applyPairingUri(raw: String) {
        try {
            val u = Uri.parse(raw.trim())
            if (u.scheme == "borukopru") {
                val h = u.host ?: ""
                val p = if (u.port > 0) u.port else 8765
                val qPin = u.getQueryParameter("pin") ?: ""
                val qUdp = u.getQueryParameter("udp")?.toIntOrNull() ?: 8766
                hostInput.setText(h)
                portInput.setText(p.toString())
                pinInput.setText(qPin)
                client.connect(h, p, qUdp, qPin)
            }
        } catch (_: Exception) {
        }
    }

    override fun onConnectionChanged(connected: Boolean, statusMessage: String) {
        runOnUiThread {
            statusLabel.text = statusMessage
            statusLabel.setTextColor(if (connected) palette.ok else palette.muted)
        }
    }

    override fun onClipboardReceived(text: String) {
        runOnUiThread {
            clipInput.setText(text)
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            cm?.setPrimaryClip(ClipData.newPlainText("BörüKöprü", text))
            Toast.makeText(this, "PC panosu alındı", Toast.LENGTH_SHORT).show()
        }
    }

    override fun onArchiveUpdated(items: List<ArchiveItem>) {
        runOnUiThread {
            archiveContainer.removeAllViews()
            for (it in items.take(25)) {
                val row = ThemePalette.makeCard(this, palette).apply {
                    layoutParams = LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.MATCH_PARENT,
                        LinearLayout.LayoutParams.WRAP_CONTENT
                    ).apply { bottomMargin = dp(6) }
                }
                val tv = TextView(this).apply {
                    text = "[${it.direction}] ${it.name} (${it.sizeHuman})"
                    setTextColor(palette.text)
                    textSize = 13f
                }
                row.addView(tv)
                archiveContainer.addView(row)
            }
        }
    }

    override fun onRemoteDrawEvent(msg: JSONObject) {
        runOnUiThread {
            stylusView.applyRemoteEvent(msg)
        }
    }

    override fun onMdnsFound(host: String, port: Int, udpPort: Int) {
        runOnUiThread {
            hostInput.setText(host)
            portInput.setText(port.toString())
            Toast.makeText(this, "PC bulundu: $host:$port (PIN girin)", Toast.LENGTH_SHORT).show()
        }
    }
}
