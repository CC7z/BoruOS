#ifndef BORU_DESKTOP_V4L2_CAM_H
#define BORU_DESKTOP_V4L2_CAM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct BoruV4l2DeviceInfo {
    char path[64];
    char name[128];
    char driver[64];
    char bus_info[64];
    uint32_t index;
    int32_t is_ir;
    int32_t has_grey;
    int32_t has_yuyv;
    int32_t has_mjpeg;
} BoruV4l2DeviceInfo;

typedef struct BoruV4l2Cam BoruV4l2Cam;

int boru_v4l2_list_devices(BoruV4l2DeviceInfo *out, int max_count);
BoruV4l2Cam *boru_v4l2_cam_open(const char *dev_path, uint32_t req_w, uint32_t req_h);
int boru_v4l2_cam_grab(
    BoruV4l2Cam *cam,
    uint8_t *rgba_out,
    size_t rgba_cap,
    uint8_t *gray_out,
    size_t gray_cap,
    uint32_t *out_w,
    uint32_t *out_h
);
void boru_v4l2_cam_close(BoruV4l2Cam *cam);

/* Masked TTY password reader for boru-kur CLI (returns bytes read, or -1 on error/non-TTY). */
int boru_tty_read_password(const char *prompt, char *out_buf, size_t buf_len);

/* Disk capacity query via POSIX statvfs (returns 0 on success). */
int boru_statvfs_bytes(const char *path, uint64_t *total_bytes, uint64_t *avail_bytes);

#ifdef __cplusplus
}
#endif

#endif /* BORU_DESKTOP_V4L2_CAM_H */
