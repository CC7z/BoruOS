#include "v4l2_cam.h"

#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/statvfs.h>
#include <termios.h>
#include <unistd.h>

static void copy_cstr(char *dst, size_t dst_len, const char *src) {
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
    if (strstr(lower, "hello") != NULL) return 1;
    if (strstr(lower, "biometric") != NULL) return 1;
    if (strstr(lower, " ir ") != NULL) return 1;
    if (strstr(lower, "ir cam") != NULL) return 1;
    if (strstr(lower, "ir-cam") != NULL) return 1;
    size_t len = strlen(lower);
    if (len >= 3 && strcmp(lower + len - 3, " ir") == 0) return 1;
    if (len >= 3 && strncmp(lower, "ir ", 3) == 0) return 1;
    return 0;
}

int boru_v4l2_list_devices(BoruV4l2DeviceInfo *out, int max_count) {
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

        BoruV4l2DeviceInfo *dev = &out[found];
        memset(dev, 0, sizeof(*dev));
        copy_cstr(dev->path, sizeof(dev->path), dev_path);
        copy_cstr(dev->name, sizeof(dev->name), (const char *)cap.card);
        copy_cstr(dev->driver, sizeof(dev->driver), (const char *)cap.driver);
        copy_cstr(dev->bus_info, sizeof(dev->bus_info), (const char *)cap.bus_info);
        dev->index = (uint32_t)idx;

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

typedef struct BoruMmapSlot {
    void *start;
    size_t length;
} BoruMmapSlot;

struct BoruV4l2Cam {
    int fd;
    uint32_t width;
    uint32_t height;
    uint32_t pixelformat;
    uint32_t bytesperline;
    uint32_t buf_count;
    int use_read;
    int streaming;
    BoruMmapSlot bufs[4];
    uint8_t *read_buf;
    size_t read_buf_cap;
};

BoruV4l2Cam *boru_v4l2_cam_open(const char *dev_path, uint32_t req_w, uint32_t req_h) {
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
    if (!(caps & V4L2_CAP_VIDEO_CAPTURE)) {
        close(fd);
        return NULL;
    }
    int can_stream = (caps & V4L2_CAP_STREAMING) != 0;
    int can_read = (caps & V4L2_CAP_READWRITE) != 0;
    if (!can_stream && !can_read) {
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
        fmt.fmt.pix.height = req_h > 0 ? req_h : 480;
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

    BoruV4l2Cam *cam = calloc(1, sizeof(*cam));
    if (!cam) {
        close(fd);
        return NULL;
    }
    cam->fd = fd;
    cam->width = fmt.fmt.pix.width;
    cam->height = fmt.fmt.pix.height;
    cam->pixelformat = fmt.fmt.pix.pixelformat;
    cam->bytesperline = fmt.fmt.pix.bytesperline;

    if (can_stream) {
        struct v4l2_requestbuffers req;
        memset(&req, 0, sizeof(req));
        req.count = 4;
        req.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        req.memory = V4L2_MEMORY_MMAP;
        if (xioctl(fd, VIDIOC_REQBUFS, &req) == 0 && req.count > 0) {
            if (req.count > 4) req.count = 4;
            cam->buf_count = req.count;
            int mmap_ok = 1;
            for (uint32_t i = 0; i < cam->buf_count; i++) {
                struct v4l2_buffer buf;
                memset(&buf, 0, sizeof(buf));
                buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                buf.memory = V4L2_MEMORY_MMAP;
                buf.index = i;
                if (xioctl(fd, VIDIOC_QUERYBUF, &buf) != 0) {
                    mmap_ok = 0;
                    break;
                }
                void *addr = mmap(NULL, buf.length, PROT_READ | PROT_WRITE, MAP_SHARED, fd, buf.m.offset);
                if (addr == MAP_FAILED) {
                    mmap_ok = 0;
                    break;
                }
                cam->bufs[i].start = addr;
                cam->bufs[i].length = buf.length;
            }
            if (mmap_ok) {
                for (uint32_t i = 0; i < cam->buf_count; i++) {
                    struct v4l2_buffer buf;
                    memset(&buf, 0, sizeof(buf));
                    buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                    buf.memory = V4L2_MEMORY_MMAP;
                    buf.index = i;
                    if (xioctl(fd, VIDIOC_QBUF, &buf) != 0) {
                        mmap_ok = 0;
                        break;
                    }
                }
            }
            if (mmap_ok) {
                enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                if (xioctl(fd, VIDIOC_STREAMON, &type) == 0) {
                    cam->streaming = 1;
                    return cam;
                }
            }
        }
    }

    if (can_read) {
        size_t sz = fmt.fmt.pix.sizeimage;
        if (sz < (size_t)cam->width * (size_t)cam->height * 2) {
            sz = (size_t)cam->width * (size_t)cam->height * 2;
        }
        cam->read_buf = malloc(sz);
        if (cam->read_buf) {
            cam->read_buf_cap = sz;
            cam->use_read = 1;
            return cam;
        }
    }

    boru_v4l2_cam_close(cam);
    return NULL;
}

static void decode_pixels(
    const uint8_t *src,
    uint32_t w,
    uint32_t h,
    uint32_t pixelformat,
    uint32_t stride,
    uint8_t *rgba_out,
    uint8_t *gray_out
) {
    if (pixelformat == V4L2_PIX_FMT_YUYV) {
        if (stride < w * 2) stride = w * 2;
        for (uint32_t y = 0; y < h; y++) {
            const uint8_t *row = src + (size_t)y * stride;
            uint8_t *rdst = rgba_out ? (rgba_out + (size_t)y * w * 4) : NULL;
            uint8_t *gdst = gray_out ? (gray_out + (size_t)y * w) : NULL;
            for (uint32_t x = 0; x + 1 < w; x += 2) {
                uint8_t y0_raw = row[x * 2 + 0];
                uint8_t y1_raw = row[x * 2 + 2];
                if (gdst) {
                    gdst[x] = y0_raw;
                    gdst[x + 1] = y1_raw;
                }
                if (rdst) {
                    int y0 = (int)y0_raw - 16;
                    int u  = (int)row[x * 2 + 1] - 128;
                    int y1 = (int)y1_raw - 16;
                    int v  = (int)row[x * 2 + 3] - 128;
                    if (y0 < 0) y0 = 0;
                    if (y1 < 0) y1 = 0;

                    int c0 = 298 * y0;
                    int c1 = 298 * y1;
                    int r_d = 409 * v;
                    int g_d = -100 * u - 208 * v;
                    int b_d = 516 * u;

                    rdst[x * 4 + 0] = clamp_u8((c0 + r_d + 128) >> 8);
                    rdst[x * 4 + 1] = clamp_u8((c0 + g_d + 128) >> 8);
                    rdst[x * 4 + 2] = clamp_u8((c0 + b_d + 128) >> 8);
                    rdst[x * 4 + 3] = 255;

                    rdst[(x + 1) * 4 + 0] = clamp_u8((c1 + r_d + 128) >> 8);
                    rdst[(x + 1) * 4 + 1] = clamp_u8((c1 + g_d + 128) >> 8);
                    rdst[(x + 1) * 4 + 2] = clamp_u8((c1 + b_d + 128) >> 8);
                    rdst[(x + 1) * 4 + 3] = 255;
                }
            }
        }
    } else if (pixelformat == V4L2_PIX_FMT_GREY) {
        if (stride < w) stride = w;
        for (uint32_t y = 0; y < h; y++) {
            const uint8_t *row = src + (size_t)y * stride;
            uint8_t *rdst = rgba_out ? (rgba_out + (size_t)y * w * 4) : NULL;
            uint8_t *gdst = gray_out ? (gray_out + (size_t)y * w) : NULL;
            if (gdst) memcpy(gdst, row, w);
            if (rdst) {
                for (uint32_t x = 0; x < w; x++) {
                    uint8_t g = row[x];
                    rdst[x * 4 + 0] = g;
                    rdst[x * 4 + 1] = g;
                    rdst[x * 4 + 2] = g;
                    rdst[x * 4 + 3] = 255;
                }
            }
        }
    } else if (pixelformat == V4L2_PIX_FMT_Y16) {
        if (stride < w * 2) stride = w * 2;
        for (uint32_t y = 0; y < h; y++) {
            const uint8_t *row = src + (size_t)y * stride;
            uint8_t *rdst = rgba_out ? (rgba_out + (size_t)y * w * 4) : NULL;
            uint8_t *gdst = gray_out ? (gray_out + (size_t)y * w) : NULL;
            for (uint32_t x = 0; x < w; x++) {
                uint16_t sample = (uint16_t)row[x * 2] | ((uint16_t)row[x * 2 + 1] << 8);
                uint8_t g = (uint8_t)(sample >> 8);
                if (gdst) gdst[x] = g;
                if (rdst) {
                    rdst[x * 4 + 0] = g;
                    rdst[x * 4 + 1] = g;
                    rdst[x * 4 + 2] = g;
                    rdst[x * 4 + 3] = 255;
                }
            }
        }
    }
}

int boru_v4l2_cam_grab(
    BoruV4l2Cam *cam,
    uint8_t *rgba_out,
    size_t rgba_cap,
    uint8_t *gray_out,
    size_t gray_cap,
    uint32_t *out_w,
    uint32_t *out_h
) {
    if (!cam || !out_w || !out_h) return -EINVAL;
    size_t px = (size_t)cam->width * (size_t)cam->height;
    if (rgba_out && rgba_cap < px * 4) return -ENOSPC;
    if (gray_out && gray_cap < px) return -ENOSPC;

    struct pollfd pfd;
    pfd.fd = cam->fd;
    pfd.events = POLLIN;
    pfd.revents = 0;
    int pr = poll(&pfd, 1, 180);
    if (pr == 0) return -EAGAIN;
    if (pr < 0) return -errno;

    if (cam->use_read) {
        ssize_t n = read(cam->fd, cam->read_buf, cam->read_buf_cap);
        if (n <= 0) return -EAGAIN;
        decode_pixels(cam->read_buf, cam->width, cam->height, cam->pixelformat, cam->bytesperline, rgba_out, gray_out);
        *out_w = cam->width;
        *out_h = cam->height;
        return 0;
    }

    struct v4l2_buffer buf;
    memset(&buf, 0, sizeof(buf));
    buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    buf.memory = V4L2_MEMORY_MMAP;
    if (xioctl(cam->fd, VIDIOC_DQBUF, &buf) != 0) {
        return -errno;
    }
    if (buf.index >= cam->buf_count || !cam->bufs[buf.index].start) {
        return -EIO;
    }

    const uint8_t *src = (const uint8_t *)cam->bufs[buf.index].start;
    decode_pixels(src, cam->width, cam->height, cam->pixelformat, cam->bytesperline, rgba_out, gray_out);
    (void)xioctl(cam->fd, VIDIOC_QBUF, &buf);
    *out_w = cam->width;
    *out_h = cam->height;
    return 0;
}

void boru_v4l2_cam_close(BoruV4l2Cam *cam) {
    if (!cam) return;
    if (cam->streaming && cam->fd >= 0) {
        enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        (void)xioctl(cam->fd, VIDIOC_STREAMOFF, &type);
        cam->streaming = 0;
    }
    for (uint32_t i = 0; i < 4; i++) {
        if (cam->bufs[i].start && cam->bufs[i].length > 0) {
            munmap(cam->bufs[i].start, cam->bufs[i].length);
            cam->bufs[i].start = NULL;
            cam->bufs[i].length = 0;
        }
    }
    if (cam->read_buf) {
        free(cam->read_buf);
        cam->read_buf = NULL;
    }
    if (cam->fd >= 0) {
        close(cam->fd);
        cam->fd = -1;
    }
    free(cam);
}

int boru_tty_read_password(const char *prompt, char *out_buf, size_t buf_len) {
    if (!out_buf || buf_len < 2) return -1;
    if (!isatty(STDIN_FILENO)) return -1;

    struct termios oldt;
    if (tcgetattr(STDIN_FILENO, &oldt) != 0) return -1;
    struct termios newt = oldt;
    newt.c_lflag &= (tcflag_t)(~ECHO);

    if (prompt && prompt[0]) {
        fputs(prompt, stderr);
        fflush(stderr);
    }
    if (tcsetattr(STDIN_FILENO, TCSANOW, &newt) != 0) return -1;

    char *res = fgets(out_buf, (int)buf_len, stdin);
    (void)tcsetattr(STDIN_FILENO, TCSANOW, &oldt);
    if (prompt && prompt[0]) {
        fputc('\n', stderr);
        fflush(stderr);
    }
    if (!res) {
        out_buf[0] = '\0';
        return -1;
    }
    size_t len = strlen(out_buf);
    while (len > 0 && (out_buf[len - 1] == '\n' || out_buf[len - 1] == '\r')) {
        out_buf[--len] = '\0';
    }
    return (int)len;
}

int boru_statvfs_bytes(const char *path, uint64_t *total_bytes, uint64_t *avail_bytes) {
    if (!path || !total_bytes || !avail_bytes) return -1;
    struct statvfs st;
    if (statvfs(path, &st) != 0) return -1;
    uint64_t fr = (uint64_t)(st.f_frsize ? st.f_frsize : st.f_bsize);
    *total_bytes = (uint64_t)st.f_blocks * fr;
    *avail_bytes = (uint64_t)st.f_bavail * fr;
    return 0;
}
