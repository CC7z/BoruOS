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
import kotlin.math.abs
import kotlin.math.atan2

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
    private var steerNorm: Float = 0f
    private var throttleVal: Float = 0f
    private var brakeVal: Float = 0f
    private val buttons = mutableMapOf(
        "a" to false, "b" to false, "x" to false, "y" to false,
        "lb" to false, "rb" to false, "select" to false, "start" to false,
    )

    private val sensorMgr = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager
    private var lastEmitMs = 0L

    private val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 6f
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

    fun calibrateCenter() {
        centerAngleRad = rawAngleRad
        steerNorm = 0f
        emitPacket(force = true)
        invalidate()
    }

    override fun onSensorChanged(event: SensorEvent) {
        if (!racingWheelMode) return
        if (event.sensor.type == Sensor.TYPE_ROTATION_VECTOR) {
            val mat = FloatArray(9)
            val ori = FloatArray(3)
            SensorManager.getRotationMatrixFromVector(mat, event.values)
            SensorManager.getOrientation(mat, ori)
            rawAngleRad = ori[1] // Pitch in landscape/portrait tilt
        } else if (event.sensor.type == Sensor.TYPE_ACCELEROMETER) {
            rawAngleRad = atan2(event.values[1].toDouble(), event.values[0].toDouble()).toFloat()
        }
        val delta = rawAngleRad - centerAngleRad
        val scaled = (delta * sensitivity).coerceIn(-1f, 1f)
        steerNorm = if (abs(scaled) < 0.025f) 0f else scaled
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
        canvas.drawColor(palette.canvas)

        val topZoneH = h * 0.42f
        val cx = w / 2f
        val cy = topZoneH * 0.52f
        val radius = minOf(w, topZoneH) * 0.36f

        if (racingWheelMode) {
            strokePaint.color = palette.border
            canvas.drawCircle(cx, cy, radius, strokePaint)
            strokePaint.color = palette.accent
            val angDeg = -90f + steerNorm * 90f
            val rad = Math.toRadians(angDeg.toDouble())
            val mx = (cx + radius * kotlin.math.cos(rad)).toFloat()
            val my = (cy + radius * kotlin.math.sin(rad)).toFloat()
            canvas.drawLine(cx, cy, mx, my, strokePaint)
            textPaint.color = palette.text
            canvas.drawText(String.format("Direksiyon: %+.2f", steerNorm), cx, cy + radius + 42f, textPaint)

            val pad = 20f
            val pedTop = topZoneH + 10f
            val pedBottom = h * 0.72f
            pedalZones[0].rect.set(pad, pedTop, w * 0.48f, pedBottom)
            pedalZones[1].rect.set(w * 0.52f, pedTop, w - pad, pedBottom)

            drawBox(canvas, pedalZones[0].rect, if (brakeVal > 0f) palette.danger else palette.surface, palette.danger, "FREN")
            drawBox(canvas, pedalZones[1].rect, if (throttleVal > 0f) palette.ok else palette.surface, palette.ok, "GAZ")
        }

        // Bottom gamepad row buttons
        val btnTop = if (racingWheelMode) h * 0.75f else h * 0.25f
        val cols = 4
        val rows = 2
        val cellW = (w - 40f) / cols
        val cellH = ((h - btnTop - 20f) / rows).coerceAtLeast(64f)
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
                if (pressed) palette.accent else palette.surface,
                palette.border,
                btnZones[i].label,
                if (pressed) palette.accentContrast else palette.text
            )
        }
    }

    private fun drawBox(
        canvas: Canvas,
        rect: RectF,
        fill: Int,
        border: Int,
        label: String,
        labelColor: Int = palette.text,
    ) {
        bgPaint.style = Paint.Style.FILL
        bgPaint.color = fill
        canvas.drawRoundRect(rect, 10f, 10f, bgPaint)
        bgPaint.style = Paint.Style.STROKE
        bgPaint.strokeWidth = 3f
        bgPaint.color = border
        canvas.drawRoundRect(rect, 10f, 10f, bgPaint)
        textPaint.color = labelColor
        canvas.drawText(label, rect.centerX(), rect.centerY() + 12f, textPaint)
    }
}
