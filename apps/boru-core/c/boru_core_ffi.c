#define _GNU_SOURCE

#include "boru_core_ffi.h"

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <linux/videodev2.h>
#include <poll.h>
#include <pwd.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/utsname.h>
#include <termios.h>
#include <unistd.h>

/* ============================================================================
 * 1. Native Linux-PAM bridge via dlopen("libpam.so.0")
 * ============================================================================ */

#define BORU_PAM_SUCCESS 0
#define BORU_PAM_DISALLOW_NULL_AUTHTOK 0x0001
#define BORU_PAM_PROMPT_ECHO_OFF 1
#define BORU_PAM_PROMPT_ECHO_ON 2
#define BORU_PAM_CONV_ERR 19

struct boru_pam_message {
    int msg_style;
    const char *msg;
};

struct boru_pam_response {
    char *resp;
    int resp_retcode;
};

struct boru_pam_credentials {
    const char *username;
    const char *password;
    int password_requested;
};

struct boru_pam_conv {
    int (*conv)(int num_msg, const struct boru_pam_message **msg,
                struct boru_pam_response **resp, void *appdata_ptr);
    void *appdata_ptr;
};

typedef int (*pam_start_fn)(const char *, const char *,
                            const struct boru_pam_conv *, void **);
typedef int (*pam_authenticate_fn)(void *, int);
typedef int (*pam_end_fn)(void *, int);

static int boru_pam_conv_cb(int num_msg, const struct boru_pam_message **msg,
                            struct boru_pam_response **resp, void *appdata_ptr) {
    if (num_msg <= 0 || num_msg > 64 || resp == NULL || appdata_ptr == NULL) {
        return BORU_PAM_CONV_ERR;
    }
    struct boru_pam_credentials *credentials = appdata_ptr;
    struct boru_pam_response *arr =
        (struct boru_pam_response *)calloc((size_t)num_msg, sizeof(*arr));
    if (arr == NULL) {
        return BORU_PAM_CONV_ERR;
    }
    for (int i = 0; i < num_msg; i++) {
        if (msg != NULL && msg[i] != NULL &&
            (msg[i]->msg_style == BORU_PAM_PROMPT_ECHO_OFF ||
             msg[i]->msg_style == BORU_PAM_PROMPT_ECHO_ON)) {
            int secret = msg[i]->msg_style == BORU_PAM_PROMPT_ECHO_OFF;
            arr[i].resp = strdup(secret ? credentials->password : credentials->username);
            credentials->password_requested |= secret;
            if (arr[i].resp == NULL) {
                for (int j = 0; j < i; j++) {
                    free(arr[j].resp);
                }
                free(arr);
                return BORU_PAM_CONV_ERR;
            }
            arr[i].resp_retcode = 0;
        }
    }
    *resp = arr;
    return BORU_PAM_SUCCESS;
}

int boru_pam_verify(const char *username, const char *password) {
    if (username == NULL || password == NULL ||
        username[0] == '\0' || password[0] == '\0') {
        return 0;
    }

    void *lib = dlopen("libpam.so.0", RTLD_LAZY);
    if (lib == NULL) {
        lib = dlopen("libpam.so", RTLD_LAZY);
    }
    if (lib == NULL) {
        return 0;
    }

    pam_start_fn fn_start = NULL;
    pam_authenticate_fn fn_auth = NULL;
    pam_end_fn fn_end = NULL;
    *(void **)(&fn_start) = dlsym(lib, "pam_start");
    *(void **)(&fn_auth) = dlsym(lib, "pam_authenticate");
    *(void **)(&fn_end) = dlsym(lib, "pam_end");

    if (fn_start == NULL || fn_auth == NULL || fn_end == NULL) {
        dlclose(lib);
        return 0;
    }

    struct boru_pam_credentials credentials = {username, password, 0};
    struct boru_pam_conv conv;
    conv.conv = boru_pam_conv_cb;
    conv.appdata_ptr = &credentials;

    const char *services[] = {"system-auth", "login", "common-auth", "su", NULL};
    void *pamh = NULL;
    int started = -1;
    for (int i = 0; services[i] != NULL; i++) {
        pamh = NULL;
        started = fn_start(services[i], username, &conv, &pamh);
        if (started == BORU_PAM_SUCCESS && pamh != NULL) {
            break;
        }
    }

    if (started != BORU_PAM_SUCCESS || pamh == NULL) {
        dlclose(lib);
        return 0;
    }

    /* A passwordless PAM session cannot authorize a forced shutdown. */
    credentials.password_requested = 0;
    int rc = fn_auth(pamh, BORU_PAM_DISALLOW_NULL_AUTHTOK);
    fn_end(pamh, rc);
    dlclose(lib);
    return rc == BORU_PAM_SUCCESS && credentials.password_requested;
}

/* ============================================================================
 * 2. Pure C11 V4L2 Camera Probe & Grayscale Capture (MMAP + read() fallback)
 * ============================================================================ */

static int xioctl(int fd, unsigned long request, void *arg) {
    int r;
    do {
        r = ioctl(fd, request, arg);
    } while (r == -1 && errno == EINTR);
    return r;
}

int boru_v4l2_probe(const char *dev_path, char *card_out, size_t card_cap,
                    int *is_capture_out, int *is_ir_fmt_out) {
    if (dev_path == NULL) {
        return -1;
    }
    if (card_out != NULL && card_cap > 0) {
        card_out[0] = '\0';
    }
    if (is_capture_out != NULL) {
        *is_capture_out = 0;
    }
    if (is_ir_fmt_out != NULL) {
        *is_ir_fmt_out = 0;
    }

    int fd = open(dev_path, O_RDWR | O_NONBLOCK);
    if (fd < 0) {
        fd = open(dev_path, O_RDONLY | O_NONBLOCK);
        if (fd < 0) {
            return -1;
        }
    }

    struct v4l2_capability cap;
    memset(&cap, 0, sizeof(cap));
    if (xioctl(fd, VIDIOC_QUERYCAP, &cap) < 0) {
        close(fd);
        return -1;
    }

    uint32_t caps = (cap.capabilities & V4L2_CAP_DEVICE_CAPS)
                        ? cap.device_caps
                        : cap.capabilities;
    int can_cap = (caps & V4L2_CAP_VIDEO_CAPTURE) ? 1 : 0;
    if (is_capture_out != NULL) {
        *is_capture_out = can_cap;
    }
    if (card_out != NULL && card_cap > 0) {
        size_t n = strnlen((const char *)cap.card, sizeof(cap.card));
        if (n >= card_cap) {
            n = card_cap - 1;
        }
        memcpy(card_out, cap.card, n);
        card_out[n] = '\0';
    }

    if (can_cap && is_ir_fmt_out != NULL) {
        struct v4l2_fmtdesc fdesc;
        memset(&fdesc, 0, sizeof(fdesc));
        fdesc.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        for (fdesc.index = 0; fdesc.index < 32; fdesc.index++) {
            if (xioctl(fd, VIDIOC_ENUM_FMT, &fdesc) < 0) {
                break;
            }
            if (fdesc.pixelformat == V4L2_PIX_FMT_GREY ||
                fdesc.pixelformat == V4L2_PIX_FMT_Y16 ||
                fdesc.pixelformat == V4L2_PIX_FMT_Y10) {
                *is_ir_fmt_out = 1;
                break;
            }
        }
    }

    close(fd);
    return 0;
}

static int convert_to_gray(const uint8_t *src, size_t src_len,
                           uint32_t pixfmt, int w, int h, uint32_t stride,
                           uint8_t *dst, int dst_w, int dst_h) {
    if (w <= 0 || h <= 0 || dst_w <= 0 || dst_h <= 0) {
        return -1;
    }

    if (pixfmt == V4L2_PIX_FMT_YUYV) {
        uint32_t row_bytes = (stride >= (uint32_t)(w * 2)) ? stride : (uint32_t)(w * 2);
        for (int y = 0; y < dst_h; y++) {
            int sy = (y * h) / dst_h;
            size_t row_off = (size_t)sy * row_bytes;
            for (int x = 0; x < dst_w; x++) {
                int sx = (x * w) / dst_w;
                size_t idx = row_off + (size_t)sx * 2u;
                dst[(size_t)y * (size_t)dst_w + (size_t)x] =
                    (idx < src_len) ? src[idx] : 0;
            }
        }
        return 0;
    }

    if (pixfmt == V4L2_PIX_FMT_GREY || pixfmt == V4L2_PIX_FMT_NV12 ||
        pixfmt == V4L2_PIX_FMT_YUV420) {
        uint32_t row_bytes = (stride >= (uint32_t)w) ? stride : (uint32_t)w;
        for (int y = 0; y < dst_h; y++) {
            int sy = (y * h) / dst_h;
            size_t row_off = (size_t)sy * row_bytes;
            for (int x = 0; x < dst_w; x++) {
                int sx = (x * w) / dst_w;
                size_t idx = row_off + (size_t)sx;
                dst[(size_t)y * (size_t)dst_w + (size_t)x] =
                    (idx < src_len) ? src[idx] : 0;
            }
        }
        return 0;
    }

    if (pixfmt == V4L2_PIX_FMT_Y16) {
        uint32_t row_bytes = (stride >= (uint32_t)(w * 2)) ? stride : (uint32_t)(w * 2);
        for (int y = 0; y < dst_h; y++) {
            int sy = (y * h) / dst_h;
            size_t row_off = (size_t)sy * row_bytes;
            for (int x = 0; x < dst_w; x++) {
                int sx = (x * w) / dst_w;
                size_t idx = row_off + (size_t)sx * 2u + 1u;
                dst[(size_t)y * (size_t)dst_w + (size_t)x] =
                    (idx < src_len) ? src[idx] : 0;
            }
        }
        return 0;
    }

    if (pixfmt == V4L2_PIX_FMT_RGB24) {
        uint32_t row_bytes = (stride >= (uint32_t)(w * 3)) ? stride : (uint32_t)(w * 3);
        for (int y = 0; y < dst_h; y++) {
            int sy = (y * h) / dst_h;
            size_t row_off = (size_t)sy * row_bytes;
            for (int x = 0; x < dst_w; x++) {
                int sx = (x * w) / dst_w;
                size_t idx = row_off + (size_t)sx * 3u;
                if (idx + 2u < src_len) {
                    uint32_t luma = (77u * src[idx] + 150u * src[idx + 1u] +
                                     29u * src[idx + 2u]) >> 8;
                    dst[(size_t)y * (size_t)dst_w + (size_t)x] = (uint8_t)luma;
                } else {
                    dst[(size_t)y * (size_t)dst_w + (size_t)x] = 0;
                }
            }
        }
        return 0;
    }

    return -2;
}

int boru_v4l2_capture_gray(const char *dev_path, uint8_t *out_gray,
                           int max_w, int max_h,
                           int *out_w, int *out_h,
                           int timeout_ms) {
    if (dev_path == NULL || out_gray == NULL || max_w <= 0 || max_h <= 0 ||
        out_w == NULL || out_h == NULL) {
        return -1;
    }
    *out_w = 0;
    *out_h = 0;

    int fd = open(dev_path, O_RDWR | O_NONBLOCK);
    if (fd < 0) {
        return -2;
    }

    struct v4l2_capability cap;
    memset(&cap, 0, sizeof(cap));
    if (xioctl(fd, VIDIOC_QUERYCAP, &cap) < 0) {
        close(fd);
        return -3;
    }
    uint32_t caps = (cap.capabilities & V4L2_CAP_DEVICE_CAPS)
                        ? cap.device_caps
                        : cap.capabilities;
    if (!(caps & V4L2_CAP_VIDEO_CAPTURE)) {
        close(fd);
        return -4;
    }

    uint32_t try_fmts[] = {
        V4L2_PIX_FMT_YUYV,
        V4L2_PIX_FMT_GREY,
        V4L2_PIX_FMT_NV12,
        V4L2_PIX_FMT_YUV420,
        V4L2_PIX_FMT_Y16,
        V4L2_PIX_FMT_RGB24,
    };

    struct v4l2_format fmt;
    int fmt_ok = 0;
    for (size_t i = 0; i < sizeof(try_fmts) / sizeof(try_fmts[0]); i++) {
        memset(&fmt, 0, sizeof(fmt));
        fmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        fmt.fmt.pix.width = (uint32_t)((max_w < 640) ? max_w : 640);
        fmt.fmt.pix.height = (uint32_t)((max_h < 480) ? max_h : 480);
        fmt.fmt.pix.pixelformat = try_fmts[i];
        fmt.fmt.pix.field = V4L2_FIELD_ANY;
        if (xioctl(fd, VIDIOC_S_FMT, &fmt) == 0 &&
            fmt.fmt.pix.pixelformat == try_fmts[i] &&
            fmt.fmt.pix.width > 0 && fmt.fmt.pix.height > 0) {
            fmt_ok = 1;
            break;
        }
    }

    if (!fmt_ok) {
        memset(&fmt, 0, sizeof(fmt));
        fmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        if (xioctl(fd, VIDIOC_G_FMT, &fmt) < 0 ||
            fmt.fmt.pix.width == 0 || fmt.fmt.pix.height == 0) {
            close(fd);
            return -5;
        }
    }

    int src_w = (int)fmt.fmt.pix.width;
    int src_h = (int)fmt.fmt.pix.height;
    int dst_w = (src_w < max_w) ? src_w : max_w;
    int dst_h = (src_h < max_h) ? src_h : max_h;
    uint32_t pixfmt = fmt.fmt.pix.pixelformat;
    uint32_t stride = fmt.fmt.pix.bytesperline;
    int poll_ms = (timeout_ms > 50) ? timeout_ms : 1500;

    /* Path A: V4L2 MMAP streaming */
    if (caps & V4L2_CAP_STREAMING) {
        struct v4l2_requestbuffers req;
        memset(&req, 0, sizeof(req));
        req.count = 2;
        req.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        req.memory = V4L2_MEMORY_MMAP;

        if (xioctl(fd, VIDIOC_REQBUFS, &req) == 0 && req.count >= 1) {
            unsigned int n_bufs = (req.count > 2) ? 2 : req.count;
            void *maps[2] = {MAP_FAILED, MAP_FAILED};
            size_t lens[2] = {0, 0};
            int mmap_ok = 1;

            for (unsigned int i = 0; i < n_bufs; i++) {
                struct v4l2_buffer buf;
                memset(&buf, 0, sizeof(buf));
                buf.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                buf.memory = V4L2_MEMORY_MMAP;
                buf.index = i;
                if (xioctl(fd, VIDIOC_QUERYBUF, &buf) < 0) {
                    mmap_ok = 0;
                    break;
                }
                lens[i] = buf.length;
                maps[i] = mmap(NULL, buf.length, PROT_READ | PROT_WRITE,
                               MAP_SHARED, fd, buf.m.offset);
                if (maps[i] == MAP_FAILED) {
                    mmap_ok = 0;
                    break;
                }
                if (xioctl(fd, VIDIOC_QBUF, &buf) < 0) {
                    mmap_ok = 0;
                    break;
                }
            }

            int result = -6;
            if (mmap_ok) {
                enum v4l2_buf_type btype = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                if (xioctl(fd, VIDIOC_STREAMON, &btype) == 0) {
                    struct pollfd pfd;
                    pfd.fd = fd;
                    pfd.events = POLLIN;
                    pfd.revents = 0;
                    if (poll(&pfd, 1, poll_ms) > 0 && (pfd.revents & POLLIN)) {
                        struct v4l2_buffer dq;
                        memset(&dq, 0, sizeof(dq));
                        dq.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                        dq.memory = V4L2_MEMORY_MMAP;
                        if (xioctl(fd, VIDIOC_DQBUF, &dq) == 0 && dq.index < n_bufs) {
                            size_t used = (dq.bytesused > 0 && dq.bytesused <= lens[dq.index])
                                              ? dq.bytesused
                                              : lens[dq.index];
                            if (convert_to_gray((const uint8_t *)maps[dq.index], used,
                                                pixfmt, src_w, src_h, stride,
                                                out_gray, dst_w, dst_h) == 0) {
                                *out_w = dst_w;
                                *out_h = dst_h;
                                result = 0;
                            }
                            xioctl(fd, VIDIOC_QBUF, &dq);
                        }
                    }
                    xioctl(fd, VIDIOC_STREAMOFF, &btype);
                }
            }

            for (unsigned int i = 0; i < n_bufs; i++) {
                if (maps[i] != MAP_FAILED) {
                    munmap(maps[i], lens[i]);
                }
            }
            if (result == 0) {
                close(fd);
                return 0;
            }
        }
    }

    /* Path B: V4L2 read() fallback */
    if (caps & V4L2_CAP_READWRITE) {
        size_t buf_sz = fmt.fmt.pix.sizeimage;
        if (buf_sz == 0) {
            buf_sz = (size_t)src_w * (size_t)src_h * 3u;
        }
        uint8_t *raw = (uint8_t *)malloc(buf_sz);
        if (raw != NULL) {
            struct pollfd pfd;
            pfd.fd = fd;
            pfd.events = POLLIN;
            pfd.revents = 0;
            int res = -7;
            if (poll(&pfd, 1, poll_ms) > 0 && (pfd.revents & POLLIN)) {
                ssize_t n = read(fd, raw, buf_sz);
                if (n > 0 && convert_to_gray(raw, (size_t)n, pixfmt, src_w, src_h,
                                             stride, out_gray, dst_w, dst_h) == 0) {
                    *out_w = dst_w;
                    *out_h = dst_h;
                    res = 0;
                }
            }
            free(raw);
            close(fd);
            return res;
        }
    }

    close(fd);
    return -8;
}

/* ============================================================================
 * 3. Socket 0660 + wheel group ownership + SO_PEERCRED authorization
 * ============================================================================ */

int boru_setup_wheel_socket(const char *sock_path) {
    if (sock_path == NULL) {
        return -1;
    }
    struct group *gr = getgrnam("wheel");
    if (gr != NULL) {
        /* Best-effort chown to wheel group (requires root or membership) */
        if (chown(sock_path, (uid_t)-1, gr->gr_gid) != 0) {
            /* Non-root EPERM is tolerated; chmod 0660 still applies below. */
        }
    }
    /* Strict 0660: NEVER 0666 */
    if (chmod(sock_path, 0660) != 0) {
        return -1;
    }
    return 0;
}

int boru_peer_is_wheel_or_root(int sock_fd) {
    struct ucred cred;
    socklen_t len = sizeof(cred);
    memset(&cred, 0, sizeof(cred));
    if (getsockopt(sock_fd, SOL_SOCKET, SO_PEERCRED, &cred, &len) != 0) {
        return 0;
    }
    if (cred.uid == 0) {
        return 1;
    }
    struct group *wheel = getgrnam("wheel");
    if (wheel == NULL) {
        return 0;
    }
    if (cred.gid == wheel->gr_gid) {
        return 1;
    }
    struct passwd *pw = getpwuid(cred.uid);
    if (pw == NULL || pw->pw_name == NULL || wheel->gr_mem == NULL) {
        return 0;
    }
    for (char **m = wheel->gr_mem; *m != NULL; m++) {
        if (strcmp(*m, pw->pw_name) == 0) {
            return 1;
        }
    }
    return 0;
}

/* ============================================================================
 * 4. Advisory flock, TTY no-echo password read, and POSIX utilities
 * ============================================================================ */

int boru_flock_fd(int fd, int lock_ex) {
    int op = lock_ex ? LOCK_EX : LOCK_UN;
    int r;
    do {
        r = flock(fd, op);
    } while (r == -1 && errno == EINTR);
    return r;
}

int boru_read_password_tty(const char *prompt, char *out_buf, size_t cap) {
    if (out_buf == NULL || cap < 2) {
        return -1;
    }
    out_buf[0] = '\0';
    if (prompt != NULL && prompt[0] != '\0') {
        fputs(prompt, stderr);
        fflush(stderr);
    }

    struct termios oldt;
    int tty_saved = 0;
    if (isatty(STDIN_FILENO) && tcgetattr(STDIN_FILENO, &oldt) == 0) {
        struct termios newt = oldt;
        newt.c_lflag &= (tcflag_t)~ECHO;
        if (tcsetattr(STDIN_FILENO, TCSANOW, &newt) == 0) {
            tty_saved = 1;
        }
    }

    char *res = fgets(out_buf, (int)cap, stdin);

    if (tty_saved) {
        tcsetattr(STDIN_FILENO, TCSANOW, &oldt);
        fputc('\n', stderr);
        fflush(stderr);
    }

    if (res == NULL) {
        out_buf[0] = '\0';
        return -1;
    }

    size_t len = strlen(out_buf);
    while (len > 0 && (out_buf[len - 1] == '\n' || out_buf[len - 1] == '\r')) {
        out_buf[--len] = '\0';
    }
    return (int)len;
}

int boru_isatty_stdin(void) {
    return isatty(STDIN_FILENO) ? 1 : 0;
}

uint32_t boru_get_uid(void) {
    return (uint32_t)getuid();
}

uint32_t boru_get_euid(void) {
    return (uint32_t)geteuid();
}

uint32_t boru_get_gid(void) {
    return (uint32_t)getgid();
}

void boru_sync(void) {
    sync();
}

int boru_kill_pid(int pid, int sig) {
    if (pid <= 1) {
        return -1;
    }
    return kill((pid_t)pid, sig);
}

uint64_t boru_statvfs_avail_bytes(const char *path) {
    if (path == NULL) {
        return 0;
    }
    struct statvfs st;
    if (statvfs(path, &st) != 0) {
        return 0;
    }
    return (uint64_t)st.f_bavail * (uint64_t)st.f_frsize;
}

int boru_uname_info(char *sysname, size_t s_cap, char *release, size_t r_cap) {
    struct utsname u;
    if (uname(&u) != 0) {
        return -1;
    }
    if (sysname != NULL && s_cap > 0) {
        snprintf(sysname, s_cap, "%s", u.sysname);
    }
    if (release != NULL && r_cap > 0) {
        snprintf(release, r_cap, "%s", u.release);
    }
    return 0;
}
