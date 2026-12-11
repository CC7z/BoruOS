package com.boruos.kopru

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import org.json.JSONObject
import kotlin.math.abs

class StylusTouchpadView(
    context: Context,
    private val client: KopruClient,
) : View(context) {

    data class Stroke(
        val color: Int,
        val width: Float,
        val eraser: Boolean,
        val points: MutableList<Triple<Float, Float, Float>> = mutableListOf(),
    )

    var palette: BoruPalette = ThemePalette.Light
        set(value) {
            field = value
            invalidate()
        }

    var touchpadMode: Boolean = false
        set(value) {
            field = value
            invalidate()
        }

    var activeColorHex: String = "#C84B31"
    var brushWidth: Float = 6f
    var forceEraser: Boolean = false

    private val localStrokes = mutableListOf<Stroke>()
    private var currentStroke: Stroke? = null
    private var hoverNorm: Pair<Float, Float>? = null
    private var lastTouchX = 0f
    private var lastTouchY = 0f
    private var downTimeMs = 0L
    private var movedDist = 0f
    private var maxPointers = 1

    private val surfaceRect = RectF()
    private val surfacePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val hoverPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 3f
        color = Color.parseColor("#D49B35")
    }
    private val hintPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textAlign = Paint.Align.CENTER
        textSize = 36f
        isFakeBoldText = true
    }
    private val subHintPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textAlign = Paint.Align.CENTER
        textSize = 28f
    }

    fun sendClick(button: String) {
        client.sendUdpOrWs(JSONObject().put("type", "touchpad_click").put("click", button))
    }

    fun clearAll(broadcast: Boolean = true) {
        localStrokes.clear()
        currentStroke = null
        if (broadcast) {
            client.sendWsJson(JSONObject().put("type", "clear"))
        }
        invalidate()
    }

    fun undo(broadcast: Boolean = true) {
        if (localStrokes.isNotEmpty()) {
            localStrokes.removeAt(localStrokes.lastIndex)
        }
        if (broadcast) {
            client.sendWsJson(JSONObject().put("type", "undo"))
        }
        invalidate()
    }

    fun applyRemoteEvent(msg: JSONObject) {
        val w = width.coerceAtLeast(1).toFloat()
        val h = height.coerceAtLeast(1).toFloat()
        when (msg.optString("type")) {
            "stroke_start" -> {
                val nx = msg.optDouble("x", 0.5).toFloat()
                val ny = msg.optDouble("y", 0.5).toFloat()
                val pr = msg.optDouble("pressure", 0.5).toFloat()
                val col = Color.parseColor(msg.optString("color", "#C84B31"))
                val st = Stroke(col, msg.optDouble("width", 4.0).toFloat(), msg.optBoolean("eraser", false))
                st.points.add(Triple(nx * w, ny * h, pr))
                localStrokes.add(st)
            }
            "stroke_point" -> {
                val st = localStrokes.lastOrNull() ?: return
                val nx = msg.optDouble("x", 0.5).toFloat()
                val ny = msg.optDouble("y", 0.5).toFloat()
                val pr = msg.optDouble("pressure", 0.5).toFloat()
                st.points.add(Triple(nx * w, ny * h, pr))
            }
            "clear" -> localStrokes.clear()
            "undo" -> if (localStrokes.isNotEmpty()) localStrokes.removeAt(localStrokes.lastIndex)
            "hover" -> {
                hoverNorm = Pair(msg.optDouble("x", 0.5).toFloat(), msg.optDouble("y", 0.5).toFloat())
            }
        }
        postInvalidate()
    }

    override fun onHoverEvent(event: MotionEvent): Boolean {
        if (touchpadMode) return super.onHoverEvent(event)
        val w = width.coerceAtLeast(1).toFloat()
        val h = height.coerceAtLeast(1).toFloat()
        when (event.actionMasked) {
            MotionEvent.ACTION_HOVER_MOVE -> {
                val nx = (event.x / w).coerceIn(0f, 1f)
                val ny = (event.y / h).coerceIn(0f, 1f)
                hoverNorm = Pair(nx, ny)
                client.sendUdpOrWs(
                    JSONObject()
                        .put("type", "hover")
                        .put("x", nx.toDouble())
                        .put("y", ny.toDouble())
                        .put("tilt", event.getAxisValue(MotionEvent.AXIS_TILT).toDouble())
                )
                invalidate()
                return true
            }
            MotionEvent.ACTION_HOVER_EXIT -> {
                hoverNorm = null
                invalidate()
                return true
            }
        }
        return super.onHoverEvent(event)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        parent?.requestDisallowInterceptTouchEvent(true)
        if (touchpadMode) {
            return handleTouchpad(event)
        }
        return handleStylusDraw(event)
    }

    private fun handleTouchpad(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                lastTouchX = event.x
                lastTouchY = event.y
                downTimeMs = System.currentTimeMillis()
                movedDist = 0f
                maxPointers = 1
                return true
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                maxPointers = maxOf(maxPointers, event.pointerCount)
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = event.x - lastTouchX
                val dy = event.y - lastTouchY
                lastTouchX = event.x
                lastTouchY = event.y
                movedDist += abs(dx) + abs(dy)
                if (event.pointerCount >= 2) {
                    val wheel = (-dy / 16f).toInt()
                    if (wheel != 0) {
                        client.sendUdpOrWs(JSONObject().put("type", "touchpad_scroll").put("wheel", wheel))
                    }
                } else if (abs(dx) > 0.5f || abs(dy) > 0.5f) {
                    client.sendUdpOrWs(
                        JSONObject()
                            .put("type", "touchpad_move")
                            .put("dx", (dx * 1.4f).toDouble())
                            .put("dy", (dy * 1.4f).toDouble())
                    )
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                val elapsed = System.currentTimeMillis() - downTimeMs
                if (elapsed < 220 && movedDist < 18f) {
                    val btn = if (maxPointers >= 2) "right" else "left"
                    client.sendUdpOrWs(JSONObject().put("type", "touchpad_click").put("click", btn))
                }
                return true
            }
        }
        return true
    }

    private fun handleStylusDraw(event: MotionEvent): Boolean {
        val w = width.coerceAtLeast(1).toFloat()
        val h = height.coerceAtLeast(1).toFloat()
        val toolType = event.getToolType(0)
        val stylusEraser = toolType == MotionEvent.TOOL_TYPE_ERASER ||
            (event.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY) != 0
        val isEraser = forceEraser || stylusEraser

        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                val pr = if (toolType == MotionEvent.TOOL_TYPE_STYLUS || toolType == MotionEvent.TOOL_TYPE_ERASER) {
                    event.pressure.coerceIn(0.15f, 1.0f)
                } else {
                    0.55f
                }
                val col = if (isEraser) palette.surface else Color.parseColor(activeColorHex)
                val st = Stroke(col, brushWidth, isEraser)
                st.points.add(Triple(event.x, event.y, pr))
                currentStroke = st
                localStrokes.add(st)

                client.sendWsJson(
                    JSONObject()
                        .put("type", "stroke_start")
                        .put("x", (event.x / w).coerceIn(0f, 1f).toDouble())
                        .put("y", (event.y / h).coerceIn(0f, 1f).toDouble())
                        .put("pressure", pr.toDouble())
                        .put("color", activeColorHex)
                        .put("width", brushWidth.toDouble())
                        .put("eraser", isEraser)
                )
                invalidate()
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val st = currentStroke ?: return true
                // Process 120Hz S Pen batched historical samples for smooth strokes
                for (i in 0 until event.historySize) {
                    val hx = event.getHistoricalX(0, i)
                    val hy = event.getHistoricalY(0, i)
                    val hp = event.getHistoricalPressure(0, i).coerceIn(0.15f, 1.0f)
                    st.points.add(Triple(hx, hy, hp))
                    client.sendUdpOrWs(
                        JSONObject()
                            .put("type", "stroke_point")
                            .put("x", (hx / w).coerceIn(0f, 1f).toDouble())
                            .put("y", (hy / h).coerceIn(0f, 1f).toDouble())
                            .put("pressure", hp.toDouble())
                    )
                }
                val pr = event.pressure.coerceIn(0.15f, 1.0f)
                st.points.add(Triple(event.x, event.y, pr))
                client.sendUdpOrWs(
                    JSONObject()
                        .put("type", "stroke_point")
                        .put("x", (event.x / w).coerceIn(0f, 1f).toDouble())
                        .put("y", (event.y / h).coerceIn(0f, 1f).toDouble())
                        .put("pressure", pr.toDouble())
                )
                invalidate()
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                currentStroke = null
                client.sendWsJson(JSONObject().put("type", "stroke_end"))
                invalidate()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val pad = ThemePalette.dp(context, 10).toFloat()
        val radius = ThemePalette.dp(context, 10).toFloat()
        canvas.drawColor(palette.canvas)
        surfaceRect.set(pad, 0f, width - pad, height - pad)
        surfacePaint.color = palette.surface
        canvas.drawRoundRect(surfaceRect, radius, radius, surfacePaint)

        if (touchpadMode) {
            hintPaint.color = palette.text
            subHintPaint.color = palette.muted
            canvas.drawText("Touchpad İmleç Modu", width / 2f, height / 2f - 18f, hintPaint)
            canvas.drawText("Sürükle: İmleç • Dokun: Sol Tık • 2 Parmak: Sağ Tık / Kaydır", width / 2f, height / 2f + 26f, subHintPaint)
            return
        }

        val path = Path()
        for (st in localStrokes) {
            if (st.points.size < 2) continue
            strokePaint.color = if (st.eraser) palette.surface else st.color
            val avgP = st.points.map { it.third }.average().toFloat()
            strokePaint.strokeWidth = (if (st.eraser) st.width * 2.5f else st.width * (0.5f + avgP)).coerceAtLeast(2f)
            path.reset()
            path.moveTo(st.points[0].first, st.points[0].second)
            for (i in 1 until st.points.size) {
                path.lineTo(st.points[i].first, st.points[i].second)
            }
            canvas.drawPath(path, strokePaint)
        }

        hoverNorm?.let { (nx, ny) ->
            canvas.drawCircle(nx * width, ny * height, 10f, hoverPaint)
        }
    }
}
