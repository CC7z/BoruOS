package com.boruos.kopru

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.view.MotionEvent
import android.view.View
import org.json.JSONObject
import java.util.Locale
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin

class GamepadGyroView(
    context: Context,
    private val client: KopruClient,
) : View(context), SensorEventListener {

    var palette: BoruPalette = ThemePalette.Light
        set(value) {
            field = value
            invalidate()
        }

    var racingWheelMode: Boolean = true
        set(value) {
            field = value
            invalidate()
        }

    var sensitivity: Float = 1.6f
    private var centerAngleRad: Float = 0f
    private var rawAngleRad: Float = 0f
    private var hasSensorSample: Boolean = false
    private var needsAutoCenter: Boolean = true
    private var steerNorm: Float = 0f
    private var throttleVal: Float = 0f
    private var brakeVal: Float = 0f
    private val buttons = mutableMapOf(
        "a" to false, "b" to false, "x" to false, "y" to false,
        "lb" to false, "rb" to false, "select" to false, "start" to false,
    )

    private val sensorMgr = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager
    private var lastEmitMs = 0L

    private val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val pointerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeWidth = 10f
    }
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textAlign = Paint.Align.CENTER
        textSize = 36f
        isFakeBoldText = true
    }

    private data class TouchZone(val id: String, val label: String, val rect: RectF = RectF())
    private val pedalZones = listOf(TouchZone("brake", "FREN"), TouchZone("throttle", "GAZ"))
    private val btnZones = listOf(
        TouchZone("lb", "LB"), TouchZone("select", "SEL"), TouchZone("start", "STA"), TouchZone("rb", "RB"),
        TouchZone("x", "X"), TouchZone("y", "Y"), TouchZone("a", "A"), TouchZone("b", "B"),
    )

    fun startSensors() {
        val rot = sensorMgr?.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
        val acc = sensorMgr?.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)
        val chosen = rot ?: acc
        if (chosen != null) {
            sensorMgr?.registerListener(this, chosen, SensorManager.SENSOR_DELAY_GAME)
        }
    }

    fun stopSensors() {
        sensorMgr?.unregisterListener(this)
    }

    fun onTabActivated() {
        if (hasSensorSample) {
            centerAngleRad = rawAngleRad
            needsAutoCenter = false
        } else {
            needsAutoCenter = true
        }
        steerNorm = 0f
        emitPacket(force = true)
        invalidate()
    }

    fun calibrateCenter() {
        if (hasSensorSample) {
            centerAngleRad = rawAngleRad
            needsAutoCenter = false
        } else {
            needsAutoCenter = true
        }
        steerNorm = 0f
        emitPacket(force = true)
        invalidate()
    }

    private fun normalizeAngle(rad: Float): Float {
        var d = rad
        while (d > PI.toFloat()) d -= (2.0 * PI).toFloat()
        while (d < -PI.toFloat()) d += (2.0 * PI).toFloat()
        return d
    }

    override fun onSensorChanged(event: SensorEvent) {
        if (!racingWheelMode) return
        if (event.sensor.type == Sensor.TYPE_ROTATION_VECTOR) {
            val mat = FloatArray(9)
            SensorManager.getRotationMatrixFromVector(mat, event.values)
            // World-up unit vector in device coordinates is row 2: (mat[6], mat[7], mat[8]).
            // Gimbal-lock-free lateral steering angle regardless of portrait upright, angled, or flat grip.
            rawAngleRad = atan2(
                -mat[6].toDouble(),
                hypot(mat[7].toDouble(), mat[8].toDouble())
            ).toFloat()
        } else if (event.sensor.type == Sensor.TYPE_ACCELEROMETER) {
            rawAngleRad = atan2(
                -event.values[0].toDouble(),
                hypot(event.values[1].toDouble(), event.values[2].toDouble())
            ).toFloat()
        } else {
            return
        }

        hasSensorSample = true
        if (needsAutoCenter) {
            centerAngleRad = rawAngleRad
            needsAutoCenter = false
            steerNorm = 0f
            emitPacket(force = true)
            invalidate()
            return
        }

        val delta = normalizeAngle(rawAngleRad - centerAngleRad)
        val scaled = (delta * sensitivity).coerceIn(-1f, 1f)
        steerNorm = if (abs(scaled) < 0.03f) 0f else scaled
        emitPacket(force = false)
        invalidate()
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}

    private fun emitPacket(force: Boolean) {
        val now = System.currentTimeMillis()
        if (!force && now - lastEmitMs < 14) return
        lastEmitMs = now
        val btnJson = JSONObject()
        buttons.forEach { (k, v) -> btnJson.put(k, v) }
        client.sendUdpOrWs(
            JSONObject()
                .put("type", "gyro")
                .put("steer", steerNorm.toDouble())
                .put("throttle", throttleVal.toDouble())
                .put("brake", brakeVal.toDouble())
                .put("buttons", btnJson)
        )
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        parent?.requestDisallowInterceptTouchEvent(true)
        throttleVal = 0f
        brakeVal = 0f
        buttons.keys.forEach { buttons[it] = false }

        val activePointers = if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            emptySet()
        } else {
            val upIdx = if (event.actionMasked == MotionEvent.ACTION_POINTER_UP) event.actionIndex else -1
            (0 until event.pointerCount).filter { it != upIdx }.toSet()
        }

        for (idx in activePointers) {
            val px = event.getX(idx)
            val py = event.getY(idx)
            if (racingWheelMode) {
                if (pedalZones[0].rect.contains(px, py)) brakeVal = 1.0f
                if (pedalZones[1].rect.contains(px, py)) throttleVal = 1.0f
            }
            for (bz in btnZones) {
                if (bz.rect.contains(px, py)) buttons[bz.id] = true
            }
        }
        emitPacket(force = true)
        invalidate()
        return true
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val w = width.toFloat()
        val h = height.toFloat()
        val corner = ThemePalette.dp(context, 10).toFloat()
        canvas.drawColor(palette.canvas)

        val topZoneH = h * 0.42f
        val cx = w / 2f
        val cy = topZoneH * 0.48f
        val radius = minOf(w, topZoneH) * 0.35f

        if (racingWheelMode) {
            bgPaint.color = palette.surface
            canvas.drawCircle(cx, cy, radius, bgPaint)
            bgPaint.color = palette.inputBg
            canvas.drawCircle(cx, cy, radius * 0.72f, bgPaint)

            pointerPaint.color = palette.accent
            val angDeg = -90f + steerNorm * 90f
            val rad = Math.toRadians(angDeg.toDouble())
            val mx = (cx + radius * 0.88f * cos(rad)).toFloat()
            val my = (cy + radius * 0.88f * sin(rad)).toFloat()
            canvas.drawLine(cx, cy, mx, my, pointerPaint)

            bgPaint.color = palette.accent
            canvas.drawCircle(cx, cy, 10f, bgPaint)

            val shown = if (abs(steerNorm) < 0.005f) 0f else steerNorm
            val label = if (shown == 0f) {
                "Direksiyon: 0.00"
            } else {
                String.format(Locale.US, "Direksiyon: %+.2f", shown)
            }
            textPaint.color = palette.text
            canvas.drawText(label, cx, cy + radius + 44f, textPaint)

            val pad = 24f
            val pedTop = topZoneH + 14f
            val pedBottom = h * 0.72f
            pedalZones[0].rect.set(pad, pedTop, w * 0.48f, pedBottom)
            pedalZones[1].rect.set(w * 0.52f, pedTop, w - pad, pedBottom)

            drawBox(
                canvas,
                pedalZones[0].rect,
                corner,
                if (brakeVal > 0f) palette.danger else palette.surface,
                "FREN",
                if (brakeVal > 0f) palette.accentContrast else palette.danger
            )
            drawBox(
                canvas,
                pedalZones[1].rect,
                corner,
                if (throttleVal > 0f) palette.ok else palette.surface,
                "GAZ",
                if (throttleVal > 0f) palette.accentContrast else palette.ok
            )
        }

        // Bottom gamepad row buttons (0px borderless tonal cards)
        val btnTop = if (racingWheelMode) h * 0.75f else h * 0.22f
        val cols = 4
        val rows = 2
        val cellW = (w - 40f) / cols
        val cellH = ((h - btnTop - 24f) / rows).coerceAtLeast(68f)
        for (i in btnZones.indices) {
            val r = i / cols
            val c = i % cols
            val left = 20f + c * cellW + 6f
            val top = btnTop + r * cellH + 6f
            btnZones[i].rect.set(left, top, left + cellW - 12f, top + cellH - 12f)
            val pressed = buttons[btnZones[i].id] == true
            drawBox(
                canvas,
                btnZones[i].rect,
                corner,
                if (pressed) palette.accent else palette.surface,
                btnZones[i].label,
                if (pressed) palette.accentContrast else palette.text
            )
        }
    }

    private fun drawBox(
        canvas: Canvas,
        rect: RectF,
        cornerRadius: Float,
        fill: Int,
        label: String,
        labelColor: Int = palette.text,
    ) {
        bgPaint.color = fill
        canvas.drawRoundRect(rect, cornerRadius, cornerRadius, bgPaint)
        textPaint.color = labelColor
        canvas.drawText(label, rect.centerX(), rect.centerY() + 12f, textPaint)
    }
}
