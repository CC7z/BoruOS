#include "hw_bridge.h"

#include <errno.h>
#include <fcntl.h>
#include <linux/rfkill.h>
#include <linux/videodev2.h>
#include <math.h>
#include <poll.h>
#include <pulse/pulseaudio.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/statvfs.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

static void copy_str(char *dst, size_t dst_len, const char *src) {
    if (!dst || dst_len == 0) {
        return;
    }
    if (!src) {
        dst[0] = '\0';
        return;
    }
    size_t n = strnlen(src, dst_len - 1);
    memcpy(dst, src, n);
    dst[n] = '\0';
}

static int xioctl(int fd, unsigned long request, void *arg) {
    int r;
    do {
        r = ioctl(fd, request, arg);
    } while (r == -1 && errno == EINTR);
    return r;
}

static uint8_t clamp_u8(int v) {
    if (v < 0) return 0;
    if (v > 255) return 255;
    return (uint8_t)v;
}

static int name_suggests_ir(const char *name) {
    if (!name) return 0;
    char lower[128];
    size_t i = 0;
    for (; name[i] && i < sizeof(lower) - 1; i++) {
        char c = name[i];
        if (c >= 'A' && c <= 'Z') c = (char)(c + 32);
        lower[i] = c;
    }
    lower[i] = '\0';
    if (strstr(lower, "infrared") != NULL) return 1;
    if (strstr(lower, " ir ") != NULL) return 1;
    if (strstr(lower, "ir cam") != NULL) return 1;
    if (strstr(lower, "ir-cam") != NULL) return 1;
    size_t len = strlen(lower);
    if (len >= 3 && strcmp(lower + len - 3, " ir") == 0) return 1;
    if (len >= 3 && strncmp(lower, "ir ", 3) == 0) return 1;
    return 0;
}

/* ---------------- V4L2 Kernel Camera Engine ---------------- */

int boru_v4l2_list_devices(BoruV4l2Device *out, int max_count) {
    if (!out || max_count <= 0) return 0;
    int found = 0;
    for (int idx = 0; idx < 64 && found < max_count; idx++) {
        char dev_path[64];
        snprintf(dev_path, sizeof(dev_path), "/dev/video%d", idx);
        int fd = open(dev_path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        if (fd < 0) continue;

        struct v4l2_capability cap;
        memset(&cap, 0, sizeof(cap));
        if (xioctl(fd, VIDIOC_QUERYCAP, &cap) != 0) {
            close(fd);
            continue;
        }
        uint32_t caps = (cap.capabilities & V4L2_CAP_DEVICE_CAPS)
                            ? cap.device_caps
                            : cap.capabilities;
        if (!(caps & V4L2_CAP_VIDEO_CAPTURE)) {
            close(fd);
            continue;
        }

        BoruV4l2Device *dev = &out[found];
        memset(dev, 0, sizeof(*dev));
        copy_str(dev->path, sizeof(dev->path), dev_path);
        copy_str(dev->name, sizeof(dev->name), (const char *)cap.card);
        copy_str(dev->driver, sizeof(dev->driver), (const char *)cap.driver);
        copy_str(dev->bus_info, sizeof(dev->bus_info), (const char *)cap.bus_info);

        int has_color = 0;
        int has_ir_fmt = 0;
        struct v4l2_fmtdesc fmt;
        for (uint32_t fi = 0; fi < 32; fi++) {
            memset(&fmt, 0, sizeof(fmt));
            fmt.index = fi;
            fmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
            if (xioctl(fd, VIDIOC_ENUM_FMT, &fmt) != 0) break;

            if (fmt.pixelformat == V4L2_PIX_FMT_GREY ||
                fmt.pixelformat == V4L2_PIX_FMT_Y16 ||
                fmt.pixelformat == V4L2_PIX_FMT_Y10) {
                dev->has_grey = 1;
                has_ir_fmt = 1;
            } else if (fmt.pixelformat == V4L2_PIX_FMT_YUYV) {
                dev->has_yuyv = 1;
                has_color = 1;
            } else if (fmt.pixelformat == V4L2_PIX_FMT_MJPEG) {
                dev->has_mjpeg = 1;
                has_color = 1;
            } else if (fmt.pixelformat == V4L2_PIX_FMT_NV12 ||
                       fmt.pixelformat == V4L2_PIX_FMT_RGB24 ||
                       fmt.pixelformat == V4L2_PIX_FMT_BGR24) {
                has_color = 1;
            }
        }
        dev->is_ir = (has_ir_fmt && !has_color) || name_suggests_ir(dev->name);
        close(fd);
        found++;
    }
    return found;
}

typedef struct BoruMmapBuf {
    void *start;
    size_t length;
} BoruMmapBuf;

struct BoruV4l2Stream {
    int fd;
    uint32_t width;
    uint32_t height;
    uint32_t pixelformat;
    uint32_t bytesperline;
    uint32_t buf_count;
    int streaming;
    BoruMmapBuf bufs[4];
};

BoruV4l2Stream *boru_v4l2_stream_open(const char *dev_path, uint32_t req_w, uint32_t req_h) {
    if (!dev_path || strncmp(dev_path, "/dev/video", 10) != 0) return NULL;
    int fd = open(dev_path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) return NULL;

    struct v4l2_capability cap;
    memset(&cap, 0, sizeof(cap));
    if (xioctl(fd, VIDIOC_QUERYCAP, &cap) != 0) {
        close(fd);
        return NULL;
    }
    uint32_t caps = (cap.capabilities & V4L2_CAP_DEVICE_CAPS)
                        ? cap.device_caps
                        : cap.capabilities;
    if (!(caps & V4L2_CAP_VIDEO_CAPTURE) || !(caps & V4L2_CAP_STREAMING)) {
        close(fd);
        return NULL;
    }

    uint32_t try_fmts[3] = { V4L2_PIX_FMT_YUYV, V4L2_PIX_FMT_GREY, V4L2_PIX_FMT_Y16 };
    struct v4l2_format fmt;
    int fmt_ok = 0;
    for (int i = 0; i < 3; i++) {
        memset(&fmt, 0, sizeof(fmt));
        fmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        fmt.fmt.pix.width = req_w > 0 ? req_w : 640;
        fmt.fmt.pix.height = req_h > 0 ? req_h : 360;
        fmt.fmt.pix.pixelformat = try_fmts[i];
        fmt.fmt.pix.field = V4L2_FIELD_ANY;
        if (xioctl(fd, VIDIOC_S_FMT, &fmt) == 0) {
            uint32_t pf = fmt.fmt.pix.pixelformat;
            if (pf == V4L2_PIX_FMT_YUYV || pf == V4L2_PIX_FMT_GREY || pf == V4L2_PIX_FMT_Y16) {
                fmt_ok = 1;
                break;
            }
        }
    }
    if (!fmt_ok || fmt.fmt.pix.width == 0 || fmt.fmt.pix.height == 0) {
        close(fd);
        return NULL;
    }

    struct v4l2_requestbuffers req;
    memset(&req, 0, sizeof(req));
    req.count = 4;
    req.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    req.memory = V4L2_MEMORY_MMAP;
    if (xioctl(fd, VIDIOC_REQBUFS, &req) != 0 || req.count == 0) {
        close(fd);
        return NULL;
    }
    if (req.count > 4) req.count = 4;

    BoruV4l2Stream *s = calloc(1, sizeof(*s));
    if (!s) {
        close(fd);
        return NULL;
    }
    s->fd = fd;
    s->width = fmt.fmt.pix.width;
    s->height = fmt.fmt.pix.height;
    s->pixelformat = fmt.fmt.pix.pixelformat;
    s->bytesperline = fmt.fmt.pix.bytesperline;
    s->buf_count = req.count;

    for (uint32_t i = 0; i < s->buf_count; i++) {
        struct v4l2_buffer buf;
        memset(&buf, 0, sizeof(buf));
        buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        buf.memory = V4L2_MEMORY_MMAP;
        buf.index = i;
        if (xioctl(fd, VIDIOC_QUERYBUF, &buf) != 0) {
            boru_v4l2_stream_close(s);
            return NULL;
        }
        void *addr = mmap(NULL, buf.length, PROT_READ | PROT_WRITE, MAP_SHARED, fd, buf.m.offset);
        if (addr == MAP_FAILED) {
            boru_v4l2_stream_close(s);
            return NULL;
        }
        s->bufs[i].start = addr;
        s->bufs[i].length = buf.length;
    }

    for (uint32_t i = 0; i < s->buf_count; i++) {
        struct v4l2_buffer buf;
        memset(&buf, 0, sizeof(buf));
        buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        buf.memory = V4L2_MEMORY_MMAP;
        buf.index = i;
        if (xioctl(fd, VIDIOC_QBUF, &buf) != 0) {
            boru_v4l2_stream_close(s);
            return NULL;
        }
    }

    enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    if (xioctl(fd, VIDIOC_STREAMON, &type) != 0) {
        boru_v4l2_stream_close(s);
        return NULL;
    }
    s->streaming = 1;
    return s;
}

int boru_v4l2_stream_grab_rgba(
    BoruV4l2Stream *stream,
    uint8_t *rgba_out,
    size_t max_bytes,
    uint32_t *out_w,
    uint32_t *out_h
) {
    if (!stream || !rgba_out || !out_w || !out_h) return -EINVAL;
    size_t needed = (size_t)stream->width * (size_t)stream->height * 4;
    if (max_bytes < needed) return -ENOSPC;

    struct pollfd pfd;
    pfd.fd = stream->fd;
    pfd.events = POLLIN;
    pfd.revents = 0;
    int pr = poll(&pfd, 1, 150);
    if (pr == 0) return -EAGAIN;
    if (pr < 0) return -errno;

    struct v4l2_buffer buf;
    memset(&buf, 0, sizeof(buf));
    buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    buf.memory = V4L2_MEMORY_MMAP;
    if (xioctl(stream->fd, VIDIOC_DQBUF, &buf) != 0) {
        return -errno;
    }
    if (buf.index >= stream->buf_count || !stream->bufs[buf.index].start) {
        return -EIO;
    }

    const uint8_t *src = (const uint8_t *)stream->bufs[buf.index].start;
    uint32_t w = stream->width;
    uint32_t h = stream->height;
    uint32_t stride = stream->bytesperline;

    if (stream->pixelformat == V4L2_PIX_FMT_YUYV) {
        if (stride < w * 2) stride = w * 2;
        for (uint32_t y = 0; y < h; y++) {
            const uint8_t *row = src + (size_t)y * stride;
            uint8_t *dst = rgba_out + (size_t)y * w * 4;
            for (uint32_t x = 0; x + 1 < w; x += 2) {
                int y0 = (int)row[x * 2 + 0] - 16;
                int u  = (int)row[x * 2 + 1] - 128;
                int y1 = (int)row[x * 2 + 2] - 16;
                int v  = (int)row[x * 2 + 3] - 128;
                if (y0 < 0) y0 = 0;
                if (y1 < 0) y1 = 0;

                int c0 = 298 * y0;
                int c1 = 298 * y1;
                int r_d = 409 * v;
                int g_d = -100 * u - 208 * v;
                int b_d = 516 * u;

                dst[x * 4 + 0] = clamp_u8((c0 + r_d + 128) >> 8);
                dst[x * 4 + 1] = clamp_u8((c0 + g_d + 128) >> 8);
                dst[x * 4 + 2] = clamp_u8((c0 + b_d + 128) >> 8);
                dst[x * 4 + 3] = 255;

                dst[(x + 1) * 4 + 0] = clamp_u8((c1 + r_d + 128) >> 8);
                dst[(x + 1) * 4 + 1] = clamp_u8((c1 + g_d + 128) >> 8);
                dst[(x + 1) * 4 + 2] = clamp_u8((c1 + b_d + 128) >> 8);
                dst[(x + 1) * 4 + 3] = 255;
            }
        }
    } else if (stream->pixelformat == V4L2_PIX_FMT_GREY) {
        if (stride < w) stride = w;
        for (uint32_t y = 0; y < h; y++) {
            const uint8_t *row = src + (size_t)y * stride;
            uint8_t *dst = rgba_out + (size_t)y * w * 4;
            for (uint32_t x = 0; x < w; x++) {
                uint8_t g = row[x];
                dst[x * 4 + 0] = g;
                dst[x * 4 + 1] = g;
                dst[x * 4 + 2] = g;
                dst[x * 4 + 3] = 255;
            }
        }
    } else if (stream->pixelformat == V4L2_PIX_FMT_Y16) {
        if (stride < w * 2) stride = w * 2;
        for (uint32_t y = 0; y < h; y++) {
            const uint8_t *row = src + (size_t)y * stride;
            uint8_t *dst = rgba_out + (size_t)y * w * 4;
            for (uint32_t x = 0; x < w; x++) {
                uint16_t sample = (uint16_t)row[x * 2] | ((uint16_t)row[x * 2 + 1] << 8);
                uint8_t g = (uint8_t)(sample >> 8);
                dst[x * 4 + 0] = g;
                dst[x * 4 + 1] = g;
                dst[x * 4 + 2] = g;
                dst[x * 4 + 3] = 255;
            }
        }
    }

    (void)xioctl(stream->fd, VIDIOC_QBUF, &buf);
    *out_w = w;
    *out_h = h;
    return 0;
}

void boru_v4l2_stream_close(BoruV4l2Stream *stream) {
    if (!stream) return;
    if (stream->streaming && stream->fd >= 0) {
        enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        (void)xioctl(stream->fd, VIDIOC_STREAMOFF, &type);
        stream->streaming = 0;
    }
    for (uint32_t i = 0; i < 4; i++) {
        if (stream->bufs[i].start && stream->bufs[i].length > 0) {
            munmap(stream->bufs[i].start, stream->bufs[i].length);
            stream->bufs[i].start = NULL;
            stream->bufs[i].length = 0;
        }
    }
    if (stream->fd >= 0) {
        close(stream->fd);
        stream->fd = -1;
    }
    free(stream);
}

/* ---------------- RFKill Kernel Radio Control ---------------- */

int boru_rfkill_set_type(uint8_t rf_type, uint8_t blocked) {
    int fd = open("/dev/rfkill", O_WRONLY | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) return -errno;
    struct rfkill_event ev;
    memset(&ev, 0, sizeof(ev));
    ev.type = rf_type;
    ev.op = RFKILL_OP_CHANGE_ALL;
    ev.soft = blocked ? 1 : 0;
    ssize_t wr = write(fd, &ev, sizeof(ev));
    int saved_err = errno;
    close(fd);
    if (wr < 0) return -saved_err;
    return 0;
}

/* ---------------- Filesystem & Kernel Syscalls ---------------- */

int boru_statvfs_info(
    const char *mount_path,
    uint64_t *total_out,
    uint64_t *avail_out,
    uint64_t *free_out
) {
    if (!mount_path || !total_out || !avail_out || !free_out) return -EINVAL;
    struct statvfs st;
    if (statvfs(mount_path, &st) != 0) return -errno;
    uint64_t bsize = st.f_frsize > 0 ? (uint64_t)st.f_frsize : (uint64_t)st.f_bsize;
    *total_out = (uint64_t)st.f_blocks * bsize;
    *avail_out = (uint64_t)st.f_bavail * bsize;
    *free_out = (uint64_t)st.f_bfree * bsize;
    return 0;
}

int boru_uname_info(
    char *sysname,
    char *release,
    char *machine,
    char *nodename,
    size_t buf_len
) {
    struct utsname u;
    if (uname(&u) != 0) return -errno;
    copy_str(sysname, buf_len, u.sysname);
    copy_str(release, buf_len, u.release);
    copy_str(machine, buf_len, u.machine);
    copy_str(nodename, buf_len, u.nodename);
    return 0;
}

/* ---------------- PipeWire / PulseAudio Native Socket Engine ---------------- */

struct BoruAudioClient {
    pa_threaded_mainloop *ml;
    pa_context *ctx;
    int connected;
};

static uint64_t mono_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000ULL + (uint64_t)(ts.tv_nsec / 1000000L);
}

static void ctx_state_cb(pa_context *c, void *userdata) {
    (void)c;
    pa_threaded_mainloop *ml = (pa_threaded_mainloop *)userdata;
    pa_threaded_mainloop_signal(ml, 0);
}

static int wait_op(pa_threaded_mainloop *ml, pa_operation *op, uint64_t timeout_ms) {
    if (!op) return -1;
    uint64_t deadline = mono_ms() + timeout_ms;
    while (pa_operation_get_state(op) == PA_OPERATION_RUNNING) {
        if (mono_ms() >= deadline) {
            pa_operation_cancel(op);
            pa_operation_unref(op);
            return -ETIMEDOUT;
        }
        pa_threaded_mainloop_wait(ml);
    }
    int ok = (pa_operation_get_state(op) == PA_OPERATION_DONE) ? 0 : -1;
    pa_operation_unref(op);
    return ok;
}

BoruAudioClient *boru_audio_new(void) {
    BoruAudioClient *cli = calloc(1, sizeof(*cli));
    if (!cli) return NULL;
    cli->ml = pa_threaded_mainloop_new();
    if (!cli->ml) {
        free(cli);
        return NULL;
    }
    pa_mainloop_api *api = pa_threaded_mainloop_get_api(cli->ml);
    cli->ctx = pa_context_new(api, "BörüAyar");
    if (!cli->ctx) {
        pa_threaded_mainloop_free(cli->ml);
        free(cli);
        return NULL;
    }
    pa_context_set_state_callback(cli->ctx, ctx_state_cb, cli->ml);

    if (pa_threaded_mainloop_start(cli->ml) < 0) {
        pa_context_unref(cli->ctx);
        pa_threaded_mainloop_free(cli->ml);
        free(cli);
        return NULL;
    }

    pa_threaded_mainloop_lock(cli->ml);
    if (pa_context_connect(cli->ctx, NULL, PA_CONTEXT_NOAUTOSPAWN, NULL) == 0) {
        uint64_t deadline = mono_ms() + 850;
        for (;;) {
            pa_context_state_t st = pa_context_get_state(cli->ctx);
            if (st == PA_CONTEXT_READY) {
                cli->connected = 1;
                break;
            }
            if (st == PA_CONTEXT_FAILED || st == PA_CONTEXT_TERMINATED) {
                break;
            }
            if (mono_ms() >= deadline) {
                break;
            }
            pa_threaded_mainloop_unlock(cli->ml);
            struct timespec nap = { 0, 20 * 1000 * 1000 };
            nanosleep(&nap, NULL);
            pa_threaded_mainloop_lock(cli->ml);
        }
    }
    pa_threaded_mainloop_unlock(cli->ml);
    return cli;
}

void boru_audio_free(BoruAudioClient *client) {
    if (!client) return;
    if (client->ml) {
        pa_threaded_mainloop_stop(client->ml);
    }
    if (client->ctx) {
        pa_context_disconnect(client->ctx);
        pa_context_unref(client->ctx);
        client->ctx = NULL;
    }
    if (client->ml) {
        pa_threaded_mainloop_free(client->ml);
        client->ml = NULL;
    }
    free(client);
}

int boru_audio_is_connected(BoruAudioClient *client) {
    if (!client || !client->ctx) return 0;
    return client->connected && (pa_context_get_state(client->ctx) == PA_CONTEXT_READY);
}

typedef struct SnapCtx {
    pa_threaded_mainloop *ml;
    BoruAudioSnapshot *snap;
} SnapCtx;

static void server_info_cb(pa_context *c, const pa_server_info *i, void *userdata) {
    (void)c;
    SnapCtx *sc = (SnapCtx *)userdata;
    if (i) {
        copy_str(sc->snap->default_sink, sizeof(sc->snap->default_sink), i->default_sink_name);
        copy_str(sc->snap->default_source, sizeof(sc->snap->default_source), i->default_source_name);
    }
    pa_threaded_mainloop_signal(sc->ml, 0);
}

static uint32_t vol_to_pct(const pa_cvolume *v) {
    if (!v || v->channels == 0) return 0;
    pa_volume_t avg = pa_cvolume_avg(v);
    double pct = ((double)avg * 100.0) / (double)PA_VOLUME_NORM;
    if (pct < 0.0) pct = 0.0;
    if (pct > 150.0) pct = 150.0;
    return (uint32_t)lround(pct);
}

static void sink_list_cb(pa_context *c, const pa_sink_info *i, int eol, void *userdata) {
    (void)c;
    SnapCtx *sc = (SnapCtx *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(sc->ml, 0);
        return;
    }
    if (!i || sc->snap->sink_count >= BORU_MAX_AUDIO_SINKS) return;
    BoruAudioSink *dst = &sc->snap->sinks[sc->snap->sink_count++];
    memset(dst, 0, sizeof(*dst));
    dst->index = i->index;
    dst->card_index = i->card;
    copy_str(dst->name, sizeof(dst->name), i->name);
    copy_str(dst->description, sizeof(dst->description), i->description);
    if (i->active_port && i->active_port->description) {
        copy_str(dst->active_port, sizeof(dst->active_port), i->active_port->description);
    }
    dst->volume_pct = vol_to_pct(&i->volume);
    dst->balance = pa_cvolume_get_balance(&i->volume, &i->channel_map);
    dst->muted = i->mute ? 1 : 0;
    dst->is_default = (sc->snap->default_sink[0] && strcmp(dst->name, sc->snap->default_sink) == 0) ? 1 : 0;
}

static void source_list_cb(pa_context *c, const pa_source_info *i, int eol, void *userdata) {
    (void)c;
    SnapCtx *sc = (SnapCtx *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(sc->ml, 0);
        return;
    }
    if (!i || sc->snap->source_count >= BORU_MAX_AUDIO_SOURCES) return;
    if (i->monitor_of_sink != PA_INVALID_INDEX) return;
    if (i->name && strstr(i->name, ".monitor") != NULL) return;
    BoruAudioSource *dst = &sc->snap->sources[sc->snap->source_count++];
    memset(dst, 0, sizeof(*dst));
    dst->index = i->index;
    dst->card_index = i->card;
    copy_str(dst->name, sizeof(dst->name), i->name);
    copy_str(dst->description, sizeof(dst->description), i->description);
    dst->volume_pct = vol_to_pct(&i->volume);
    dst->muted = i->mute ? 1 : 0;
    dst->is_default = (sc->snap->default_source[0] && strcmp(dst->name, sc->snap->default_source) == 0) ? 1 : 0;
}

static void sink_input_list_cb(pa_context *c, const pa_sink_input_info *i, int eol, void *userdata) {
    (void)c;
    SnapCtx *sc = (SnapCtx *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(sc->ml, 0);
        return;
    }
    if (!i || sc->snap->sink_input_count >= BORU_MAX_SINK_INPUTS) return;
    BoruAudioSinkInput *dst = &sc->snap->sink_inputs[sc->snap->sink_input_count++];
    memset(dst, 0, sizeof(*dst));
    dst->index = i->index;
    dst->sink_index = i->sink;
    const char *app = i->proplist ? pa_proplist_gets(i->proplist, PA_PROP_APPLICATION_NAME) : NULL;
    const char *media = i->proplist ? pa_proplist_gets(i->proplist, PA_PROP_MEDIA_NAME) : NULL;
    copy_str(dst->app_name, sizeof(dst->app_name), app ? app : (i->name ? i->name : "Uygulama"));
    copy_str(dst->media_name, sizeof(dst->media_name), media ? media : (i->name ? i->name : ""));
    dst->volume_pct = vol_to_pct(&i->volume);
    dst->muted = i->mute ? 1 : 0;
}

static void card_list_cb(pa_context *c, const pa_card_info *i, int eol, void *userdata) {
    (void)c;
    SnapCtx *sc = (SnapCtx *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(sc->ml, 0);
        return;
    }
    if (!i || sc->snap->card_count >= BORU_MAX_AUDIO_CARDS) return;
    BoruAudioCard *dst = &sc->snap->cards[sc->snap->card_count++];
    memset(dst, 0, sizeof(*dst));
    dst->index = i->index;
    copy_str(dst->name, sizeof(dst->name), i->name);
    const char *desc = i->proplist ? pa_proplist_gets(i->proplist, PA_PROP_DEVICE_DESCRIPTION) : NULL;
    copy_str(dst->description, sizeof(dst->description), desc ? desc : i->name);
    if (i->active_profile2 && i->active_profile2->name) {
        copy_str(dst->active_profile, sizeof(dst->active_profile), i->active_profile2->name);
    }
    for (uint32_t pi = 0; pi < i->n_profiles && dst->profile_count < BORU_MAX_CARD_PROFILES; pi++) {
        const pa_card_profile_info2 *p = i->profiles2 ? i->profiles2[pi] : NULL;
        if (!p || !p->name) continue;
        BoruAudioCardProfile *dp = &dst->profiles[dst->profile_count++];
        copy_str(dp->name, sizeof(dp->name), p->name);
        copy_str(dp->description, sizeof(dp->description), p->description ? p->description : p->name);
        dp->available = p->available ? 1 : 0;
    }
}

int boru_audio_get_snapshot(BoruAudioClient *client, BoruAudioSnapshot *out) {
    if (!out) return -EINVAL;
    memset(out, 0, sizeof(*out));
    if (!boru_audio_is_connected(client)) return -ENOTCONN;

    out->connected = 1;
    SnapCtx sc = { client->ml, out };

    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_get_server_info(client->ctx, server_info_cb, &sc), 900);
    wait_op(client->ml, pa_context_get_sink_info_list(client->ctx, sink_list_cb, &sc), 900);
    wait_op(client->ml, pa_context_get_source_info_list(client->ctx, source_list_cb, &sc), 900);
    wait_op(client->ml, pa_context_get_sink_input_info_list(client->ctx, sink_input_list_cb, &sc), 900);
    wait_op(client->ml, pa_context_get_card_info_list(client->ctx, card_list_cb, &sc), 900);
    pa_threaded_mainloop_unlock(client->ml);
    return 0;
}

typedef struct OpSuccess {
    pa_threaded_mainloop *ml;
    int success;
} OpSuccess;

static void success_cb(pa_context *c, int success, void *userdata) {
    (void)c;
    OpSuccess *os = (OpSuccess *)userdata;
    os->success = success;
    pa_threaded_mainloop_signal(os->ml, 0);
}

typedef struct VolTarget {
    pa_threaded_mainloop *ml;
    pa_cvolume vol;
    pa_channel_map map;
    int found;
} VolTarget;

static void single_sink_cb(pa_context *c, const pa_sink_info *i, int eol, void *userdata) {
    (void)c;
    VolTarget *vt = (VolTarget *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(vt->ml, 0);
        return;
    }
    if (i) {
        vt->vol = i->volume;
        vt->map = i->channel_map;
        vt->found = 1;
    }
}

static void single_source_cb(pa_context *c, const pa_source_info *i, int eol, void *userdata) {
    (void)c;
    VolTarget *vt = (VolTarget *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(vt->ml, 0);
        return;
    }
    if (i) {
        vt->vol = i->volume;
        vt->map = i->channel_map;
        vt->found = 1;
    }
}

static void single_si_cb(pa_context *c, const pa_sink_input_info *i, int eol, void *userdata) {
    (void)c;
    VolTarget *vt = (VolTarget *)userdata;
    if (eol > 0) {
        pa_threaded_mainloop_signal(vt->ml, 0);
        return;
    }
    if (i) {
        vt->vol = i->volume;
        vt->map = i->channel_map;
        vt->found = 1;
    }
}

static pa_volume_t pct_to_vol(uint32_t pct) {
    if (pct > 150) pct = 150;
    return (pa_volume_t)lround(((double)pct * (double)PA_VOLUME_NORM) / 100.0);
}

int boru_audio_set_sink_volume(BoruAudioClient *client, uint32_t idx, uint32_t pct, float balance) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    if (balance < -1.0f) balance = -1.0f;
    if (balance > 1.0f) balance = 1.0f;

    pa_threaded_mainloop_lock(client->ml);
    VolTarget vt;
    memset(&vt, 0, sizeof(vt));
    vt.ml = client->ml;
    wait_op(client->ml, pa_context_get_sink_info_by_index(client->ctx, idx, single_sink_cb, &vt), 700);
    if (!vt.found) {
        pa_threaded_mainloop_unlock(client->ml);
        return -ENOENT;
    }
    pa_cvolume_set(&vt.vol, vt.vol.channels, pct_to_vol(pct));
    if (pa_channel_map_can_balance(&vt.map)) {
        pa_cvolume_set_balance(&vt.vol, &vt.map, balance);
    }
    OpSuccess os = { client->ml, 0 };
    wait_op(client->ml, pa_context_set_sink_volume_by_index(client->ctx, idx, &vt.vol, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_sink_mute(BoruAudioClient *client, uint32_t idx, int muted) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    OpSuccess os = { client->ml, 0 };
    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_set_sink_mute_by_index(client->ctx, idx, muted ? 1 : 0, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_default_sink(BoruAudioClient *client, const char *name) {
    if (!boru_audio_is_connected(client) || !name) return -ENOTCONN;
    OpSuccess os = { client->ml, 0 };
    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_set_default_sink(client->ctx, name, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_source_volume(BoruAudioClient *client, uint32_t idx, uint32_t pct) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    pa_threaded_mainloop_lock(client->ml);
    VolTarget vt;
    memset(&vt, 0, sizeof(vt));
    vt.ml = client->ml;
    wait_op(client->ml, pa_context_get_source_info_by_index(client->ctx, idx, single_source_cb, &vt), 700);
    if (!vt.found) {
        pa_threaded_mainloop_unlock(client->ml);
        return -ENOENT;
    }
    pa_cvolume_set(&vt.vol, vt.vol.channels, pct_to_vol(pct));
    OpSuccess os = { client->ml, 0 };
    wait_op(client->ml, pa_context_set_source_volume_by_index(client->ctx, idx, &vt.vol, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_source_mute(BoruAudioClient *client, uint32_t idx, int muted) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    OpSuccess os = { client->ml, 0 };
    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_set_source_mute_by_index(client->ctx, idx, muted ? 1 : 0, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_default_source(BoruAudioClient *client, const char *name) {
    if (!boru_audio_is_connected(client) || !name) return -ENOTCONN;
    OpSuccess os = { client->ml, 0 };
    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_set_default_source(client->ctx, name, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_sink_input_volume(BoruAudioClient *client, uint32_t idx, uint32_t pct) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    pa_threaded_mainloop_lock(client->ml);
    VolTarget vt;
    memset(&vt, 0, sizeof(vt));
    vt.ml = client->ml;
    wait_op(client->ml, pa_context_get_sink_input_info(client->ctx, idx, single_si_cb, &vt), 700);
    if (!vt.found) {
        pa_threaded_mainloop_unlock(client->ml);
        return -ENOENT;
    }
    pa_cvolume_set(&vt.vol, vt.vol.channels, pct_to_vol(pct));
    OpSuccess os = { client->ml, 0 };
    wait_op(client->ml, pa_context_set_sink_input_volume(client->ctx, idx, &vt.vol, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_sink_input_mute(BoruAudioClient *client, uint32_t idx, int muted) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    OpSuccess os = { client->ml, 0 };
    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_set_sink_input_mute(client->ctx, idx, muted ? 1 : 0, success_cb, &os), 700);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

int boru_audio_set_card_profile(BoruAudioClient *client, uint32_t card_idx, const char *profile_name) {
    if (!boru_audio_is_connected(client) || !profile_name) return -ENOTCONN;
    OpSuccess os = { client->ml, 0 };
    pa_threaded_mainloop_lock(client->ml);
    wait_op(client->ml, pa_context_set_card_profile_by_index(client->ctx, card_idx, profile_name, success_cb, &os), 900);
    pa_threaded_mainloop_unlock(client->ml);
    return os.success ? 0 : -EIO;
}

static void stream_state_cb(pa_stream *s, void *userdata) {
    (void)s;
    pa_threaded_mainloop *ml = (pa_threaded_mainloop *)userdata;
    pa_threaded_mainloop_signal(ml, 0);
}

static void stream_drain_cb(pa_stream *s, int success, void *userdata) {
    (void)s;
    (void)success;
    pa_threaded_mainloop *ml = (pa_threaded_mainloop *)userdata;
    pa_threaded_mainloop_signal(ml, 0);
}

int boru_audio_play_test_tone(BoruAudioClient *client, const char *sink_name, int channel) {
    if (!boru_audio_is_connected(client)) return -ENOTCONN;
    const uint32_t rate = 44100;
    const uint32_t frames = (uint32_t)(rate * 0.45);
    float *pcm = calloc((size_t)frames * 2, sizeof(float));
    if (!pcm) return -ENOMEM;

    double freq = (channel == 0) ? 440.0 : ((channel == 1) ? 523.25 : 493.88);
    for (uint32_t i = 0; i < frames; i++) {
        double t = (double)i / (double)rate;
        double env = 0.5 * (1.0 - cos(2.0 * M_PI * (double)i / (double)(frames - 1)));
        float sample = (float)(0.28 * env * sin(2.0 * M_PI * freq * t));
        pcm[i * 2 + 0] = (channel == 0 || channel == 2) ? sample : 0.0f;
        pcm[i * 2 + 1] = (channel == 1 || channel == 2) ? sample : 0.0f;
    }

    pa_sample_spec ss;
    ss.format = PA_SAMPLE_FLOAT32LE;
    ss.rate = rate;
    ss.channels = 2;

    pa_threaded_mainloop_lock(client->ml);
    pa_stream *s = pa_stream_new(client->ctx, "Hoparlör Testi", &ss, NULL);
    if (!s) {
        pa_threaded_mainloop_unlock(client->ml);
        free(pcm);
        return -EIO;
    }
    pa_stream_set_state_callback(s, stream_state_cb, client->ml);
    const char *target = (sink_name && sink_name[0]) ? sink_name : NULL;
    if (pa_stream_connect_playback(s, target, NULL, PA_STREAM_NOFLAGS, NULL, NULL) < 0) {
        pa_stream_unref(s);
        pa_threaded_mainloop_unlock(client->ml);
        free(pcm);
        return -EIO;
    }

    uint64_t deadline = mono_ms() + 800;
    while (pa_stream_get_state(s) == PA_STREAM_CREATING && mono_ms() < deadline) {
        pa_threaded_mainloop_wait(client->ml);
    }
    int rc = -EIO;
    if (pa_stream_get_state(s) == PA_STREAM_READY) {
        size_t nbytes = (size_t)frames * 2 * sizeof(float);
        if (pa_stream_write(s, pcm, nbytes, NULL, 0, PA_SEEK_RELATIVE) == 0) {
            pa_operation *op = pa_stream_drain(s, stream_drain_cb, client->ml);
            wait_op(client->ml, op, 1200);
            rc = 0;
        }
    }
    pa_stream_disconnect(s);
    pa_stream_unref(s);
    pa_threaded_mainloop_unlock(client->ml);
    free(pcm);
    return rc;
}
