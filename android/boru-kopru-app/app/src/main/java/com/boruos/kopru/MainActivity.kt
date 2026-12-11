package com.boruos.kopru

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Bundle
import android.text.InputType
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
    private var isConnected: Boolean = false

    private lateinit var rootLayout: LinearLayout
    private lateinit var statusBar: LinearLayout
    private lateinit var titleTv: TextView
    private lateinit var statusLabel: TextView
    private lateinit var themeBtn: Button
    private lateinit var tabBar: LinearLayout
    private lateinit var contentFrame: FrameLayout

    private lateinit var hostInput: EditText
    private lateinit var portInput: EditText
    private lateinit var pinInput: EditText
    private lateinit var clipInput: EditText
    private lateinit var archiveContainer: LinearLayout

    private lateinit var pairCard: LinearLayout
    private lateinit var clipCard: LinearLayout
    private lateinit var stylusToolCard: LinearLayout
    private lateinit var gamepadBarCard: LinearLayout
    private lateinit var drawToolsRow: LinearLayout
    private lateinit var touchpadToolsRow: LinearLayout

    private lateinit var btnQr: Button
    private lateinit var btnMdns: Button
    private lateinit var btnConn: Button
    private lateinit var btnSendClip: Button
    private lateinit var btnPullClip: Button
    private lateinit var btnSendFiles: Button
    private lateinit var btnStylusMode: Button
    private lateinit var btnTouchpadMode: Button
    private lateinit var btnBrushSize: Button
    private lateinit var btnErase: Button
    private lateinit var btnUndo: Button
    private lateinit var btnClr: Button
    private lateinit var btnLeftClick: Button
    private lateinit var btnRightClick: Button
    private lateinit var btnGamepadMode: Button
    private lateinit var btnCalibrate: Button

    private val themedCards = mutableListOf<LinearLayout>()
    private val themedHeaders = mutableListOf<TextView>()
    private val themedHints = mutableListOf<TextView>()
    private val themedInputs = mutableListOf<EditText>()
    private val colorDotViews = mutableListOf<Pair<View, String>>()

    private lateinit var stylusView: StylusTouchpadView
    private lateinit var gamepadView: GamepadGyroView

    private val tabButtons = mutableListOf<Button>()
    private val tabContainers = mutableListOf<View>()
    private var activeTab = 0
    private val brushSizes = listOf(3f, 6f, 11f)
    private var brushSizeIdx = 1
    private var lastArchiveItems: List<ArchiveItem> = emptyList()

    private val qrLauncher = registerForActivityResult(ScanContract()) { result ->
        val raw = result.contents ?: return@registerForActivityResult
        applyPairingUri(raw)
    }

    private val filePickerLauncher = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        for (uri in uris) {
            client.uploadUri(contentResolver, uri) { _, msg ->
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
        if (activeTab == 3) {
            gamepadView.onTabActivated()
        }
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

    private fun makeSectionHeader(text: String): TextView {
        return TextView(this).apply {
            this.text = text
            textSize = 12f
            typeface = Typeface.create("sans-serif", Typeface.BOLD)
            setTextColor(palette.muted)
            setPadding(0, 0, 0, dp(8))
            themedHeaders.add(this)
        }
    }

    private fun buildUi() {
        themedCards.clear()
        themedHeaders.clear()
        themedHints.clear()
        themedInputs.clear()
        colorDotViews.clear()

        rootLayout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(palette.canvas)
        }

        // Boru OS flat borderless header strip + top-right circular control dots
        statusBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(12), dp(8), dp(12), dp(8))
            setBackgroundColor(palette.surface)
        }
        titleTv = TextView(this).apply {
            text = "BörüKöprü"
            textSize = 15f
            setTextColor(palette.text)
            setTypeface(null, Typeface.BOLD)
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        }
        statusLabel = TextView(this).apply {
            text = "Bağlı değil"
            textSize = 12f
            setTextColor(palette.muted)
            setPadding(0, 0, dp(10), 0)
        }
        themeBtn = Button(this).apply {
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

        // 4 Module Navigation Tabs (0px borderless tonal pills)
        tabBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(10), dp(8), dp(10), dp(8))
            setBackgroundColor(palette.canvas)
        }
        tabButtons.clear()
        val titles = listOf("Eşleştir", "Pano", "Çizim", "Direksiyon")
        for ((idx, t) in titles.withIndex()) {
            val b = Button(this).apply {
                text = t
                layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginStart = dp(3)
                    marginEnd = dp(3)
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
            val p = dp(12)
            setPadding(p, dp(4), p, p)
        }
        pairCard = ThemePalette.makeCard(this, palette).also { themedCards.add(it) }
        pairCard.addView(makeSectionHeader("PC BAĞLANTI BİLGİLERİ"))

        hostInput = EditText(this).apply {
            hint = "PC IP Adresi (örn: 192.168.1.25)"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            isSingleLine = true
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) }
        }.also { themedInputs.add(it) }

        portInput = EditText(this).apply {
            hint = "Port (8765)"
            setText("8765")
            inputType = InputType.TYPE_CLASS_NUMBER
            isSingleLine = true
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) }
        }.also { themedInputs.add(it) }

        pinInput = EditText(this).apply {
            hint = "6 Haneli Eşleştirme PIN"
            inputType = InputType.TYPE_CLASS_NUMBER
            isSingleLine = true
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(12) }
        }.also { themedInputs.add(it) }

        val btnRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        btnQr = Button(this).apply {
            text = "QR Tara"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener {
                val opts = ScanOptions().apply {
                    setCaptureActivity(PortraitCaptureActivity::class.java)
                    setPrompt("PC'deki BörüKöprü QR Kodunu Tarayın")
                    setBeepEnabled(false)
                    setOrientationLocked(true)
                }
                qrLauncher.launch(opts)
            }
        }
        btnMdns = Button(this).apply {
            text = "Wi-Fi Ara"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener {
                client.startMdnsDiscovery()
                Toast.makeText(this@MainActivity, "BörüKöprü mDNS aranıyor...", Toast.LENGTH_SHORT).show()
            }
        }
        btnConn = Button(this).apply {
            text = "Bağlan"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener {
                val p = portInput.text.toString().toIntOrNull() ?: 8765
                client.connect(hostInput.text.toString(), p, 8766, pinInput.text.toString())
            }
        }
        btnRow.addView(btnQr)
        btnRow.addView(btnMdns)
        btnRow.addView(btnConn)

        pairCard.addView(hostInput)
        pairCard.addView(portInput)
        pairCard.addView(pinInput)
        pairCard.addView(btnRow)
        col.addView(pairCard)
        sc.addView(col)
        return sc
    }

    private fun buildSyncTab(): View {
        val sc = ScrollView(this)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(12)
            setPadding(p, dp(4), p, p)
        }
        clipCard = ThemePalette.makeCard(this, palette).also { themedCards.add(it) }
        clipCard.addView(makeSectionHeader("ORTAK PANO & HIZLI AKTARIM"))

        clipInput = EditText(this).apply {
            hint = "PC panosuna gönderilecek metin..."
            minLines = 3
            gravity = Gravity.TOP or Gravity.START
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(10) }
        }.also { themedInputs.add(it) }

        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        btnSendClip = Button(this).apply {
            text = "Gönder"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener {
                val t = clipInput.text.toString()
                if (t.isNotEmpty()) client.sendClipboard(t)
            }
        }
        btnPullClip = Button(this).apply {
            text = "Pano Al"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener { client.requestClipboard() }
        }
        btnSendFiles = Button(this).apply {
            text = "Dosya Seç"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener { filePickerLauncher.launch(arrayOf("*/*")) }
        }
        row.addView(btnSendClip)
        row.addView(btnPullClip)
        row.addView(btnSendFiles)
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

        val topWrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(10), dp(4), dp(10), dp(8))
        }
        stylusToolCard = ThemePalette.makeCard(this, palette).also { themedCards.add(it) }

        // Mode toggle row: S Pen Live Draw <-> Touchpad Cursor
        val modeRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) }
        }
        btnStylusMode = Button(this).apply {
            text = "S Pen Canlı Çizim"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener { setStylusMode(false) }
        }
        btnTouchpadMode = Button(this).apply {
            text = "Touchpad İmleç"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener { setStylusMode(true) }
        }
        modeRow.addView(btnStylusMode)
        modeRow.addView(btnTouchpadMode)
        stylusToolCard.addView(modeRow)

        // Drawing tools: color dots + brush size + Silgi + Geri Al + Temizle
        drawToolsRow = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        val colorAndSizeRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) }
        }
        val swatchHexes = listOf("#C84B31", "#D49B35", "#5E8B7E", "INK")
        for (hex in swatchHexes) {
            val dot = View(this).apply {
                layoutParams = LinearLayout.LayoutParams(dp(26), dp(26)).apply {
                    marginEnd = dp(8)
                }
                setOnClickListener {
                    stylusView.forceEraser = false
                    stylusView.activeColorHex = resolveSwatchHex(hex)
                    btnErase.text = "Silgi"
                    updateSwatchIndicators()
                    rebuildButtonStyles()
                }
            }
            colorDotViews.add(Pair(dot, hex))
            colorAndSizeRow.addView(dot)
        }
        val spacer = View(this).apply {
            layoutParams = LinearLayout.LayoutParams(0, 1, 1f)
        }
        colorAndSizeRow.addView(spacer)

        btnBrushSize = Button(this).apply {
            text = "Kalınlık: 6px"
            setOnClickListener {
                brushSizeIdx = (brushSizeIdx + 1) % brushSizes.size
                val sz = brushSizes[brushSizeIdx]
                stylusView.brushWidth = sz
                text = "Kalınlık: ${sz.toInt()}px"
            }
        }
        colorAndSizeRow.addView(btnBrushSize)

        val actionRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        btnErase = Button(this).apply {
            text = "Silgi"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener {
                stylusView.forceEraser = !stylusView.forceEraser
                text = if (stylusView.forceEraser) "Silgi Açık" else "Silgi"
                rebuildButtonStyles()
            }
        }
        btnUndo = Button(this).apply {
            text = "Geri Al"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener { stylusView.undo(true) }
        }
        btnClr = Button(this).apply {
            text = "Temizle"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener { stylusView.clearAll(true) }
        }
        actionRow.addView(btnErase)
        actionRow.addView(btnUndo)
        actionRow.addView(btnClr)

        drawToolsRow.addView(colorAndSizeRow)
        drawToolsRow.addView(actionRow)
        stylusToolCard.addView(drawToolsRow)

        // Touchpad quick actions row
        touchpadToolsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            visibility = View.GONE
        }
        btnLeftClick = Button(this).apply {
            text = "Sol Tık"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener { stylusView.sendClick("left") }
        }
        btnRightClick = Button(this).apply {
            text = "Sağ Tık"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener { stylusView.sendClick("right") }
        }
        touchpadToolsRow.addView(btnLeftClick)
        touchpadToolsRow.addView(btnRightClick)
        stylusToolCard.addView(touchpadToolsRow)

        topWrap.addView(stylusToolCard)
        stylusView = StylusTouchpadView(this, client).apply {
            layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f)
        }
        col.addView(topWrap)
        col.addView(stylusView)
        return col
    }

    private fun resolveSwatchHex(key: String): String {
        return if (key == "INK") {
            if (palette.isDark) "#F2E6D8" else "#2B3033"
        } else {
            key
        }
    }

    private fun updateSwatchIndicators() {
        for ((dot, key) in colorDotViews) {
            val hex = resolveSwatchHex(key)
            dot.background = ThemePalette.makeCircle(Color.parseColor(hex))
            val selected = !stylusView.forceEraser && stylusView.activeColorHex.equals(hex, ignoreCase = true)
            dot.scaleX = if (selected) 1.22f else 0.92f
            dot.scaleY = if (selected) 1.22f else 0.92f
            dot.alpha = if (selected) 1.0f else 0.72f
        }
    }

    private fun setStylusMode(touchpad: Boolean) {
        stylusView.touchpadMode = touchpad
        drawToolsRow.visibility = if (touchpad) View.GONE else View.VISIBLE
        touchpadToolsRow.visibility = if (touchpad) View.VISIBLE else View.GONE
        rebuildButtonStyles()
    }

    private fun buildGamepadTab(): View {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val topWrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(10), dp(4), dp(10), dp(8))
        }
        gamepadBarCard = ThemePalette.makeCard(this, palette).also { themedCards.add(it) }
        val bar = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        btnGamepadMode = Button(this).apply {
            text = "Yarış Direksiyonu"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginEnd = dp(6)
            }
            setOnClickListener {
                gamepadView.racingWheelMode = !gamepadView.racingWheelMode
                text = if (gamepadView.racingWheelMode) "Yarış Direksiyonu" else "Gamepad Modu"
                if (gamepadView.racingWheelMode) {
                    gamepadView.onTabActivated()
                }
            }
        }
        btnCalibrate = Button(this).apply {
            text = "Merkezi Sıfırla"
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener {
                gamepadView.calibrateCenter()
                Toast.makeText(this@MainActivity, "Direksiyon merkezi 0.00 olarak ayarlandı", Toast.LENGTH_SHORT).show()
            }
        }
        bar.addView(btnGamepadMode)
        bar.addView(btnCalibrate)
        gamepadBarCard.addView(bar)
        topWrap.addView(gamepadBarCard)

        gamepadView = GamepadGyroView(this, client).apply {
            layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f)
        }
        col.addView(topWrap)
        col.addView(gamepadView)
        return col
    }

    private fun selectTab(idx: Int) {
        activeTab = idx
        for ((i, v) in tabContainers.withIndex()) {
            v.visibility = if (i == idx) View.VISIBLE else View.GONE
        }
        for ((i, b) in tabButtons.withIndex()) {
            ThemePalette.styleFlatButton(b, this, palette, if (i == idx) "primary" else "surface")
        }
        if (idx == 3) {
            gamepadView.onTabActivated()
        }
    }

    private fun rebuildButtonStyles() {
        ThemePalette.styleFlatButton(themeBtn, this, palette, "default")
        ThemePalette.styleFlatButton(btnQr, this, palette, "default")
        ThemePalette.styleFlatButton(btnMdns, this, palette, "ok")
        ThemePalette.styleFlatButton(btnConn, this, palette, "primary")

        ThemePalette.styleFlatButton(btnSendClip, this, palette, "primary")
        ThemePalette.styleFlatButton(btnPullClip, this, palette, "default")
        ThemePalette.styleFlatButton(btnSendFiles, this, palette, "ok")

        ThemePalette.styleFlatButton(btnStylusMode, this, palette, if (!stylusView.touchpadMode) "primary" else "default")
        ThemePalette.styleFlatButton(btnTouchpadMode, this, palette, if (stylusView.touchpadMode) "primary" else "default")
        ThemePalette.styleFlatButton(btnBrushSize, this, palette, "default")
        ThemePalette.styleFlatButton(btnErase, this, palette, if (stylusView.forceEraser) "warn" else "default")
        ThemePalette.styleFlatButton(btnUndo, this, palette, "default")
        ThemePalette.styleFlatButton(btnClr, this, palette, "danger")
        ThemePalette.styleFlatButton(btnLeftClick, this, palette, "primary")
        ThemePalette.styleFlatButton(btnRightClick, this, palette, "default")

        ThemePalette.styleFlatButton(btnGamepadMode, this, palette, "primary")
        ThemePalette.styleFlatButton(btnCalibrate, this, palette, "ok")
    }

    private fun rebuildColors() {
        rootLayout.setBackgroundColor(palette.canvas)
        statusBar.setBackgroundColor(palette.surface)
        titleTv.setTextColor(palette.text)
        statusLabel.setTextColor(if (isConnected) palette.ok else palette.muted)
        tabBar.setBackgroundColor(palette.canvas)

        for (c in themedCards) {
            c.background = ThemePalette.makeFlatBox(this, palette.surface, 10)
        }
        for (h in themedHeaders) {
            h.setTextColor(palette.muted)
        }
        for (hint in themedHints) {
            hint.setTextColor(palette.muted)
        }
        for (inp in themedInputs) {
            ThemePalette.styleFlatInput(inp, this, palette)
        }

        stylusView.palette = palette
        gamepadView.palette = palette
        updateSwatchIndicators()
        rebuildButtonStyles()
        selectTab(activeTab)
        renderArchiveItems()
    }

    private fun renderArchiveItems() {
        archiveContainer.removeAllViews()
        for (it in lastArchiveItems.take(25)) {
            val row = ThemePalette.makeCard(this, palette).apply {
                layoutParams = LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(8) }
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
        isConnected = connected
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
        lastArchiveItems = items
        runOnUiThread {
            renderArchiveItems()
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
