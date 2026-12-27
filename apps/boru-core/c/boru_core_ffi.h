#ifndef BORU_CORE_FFI_H
#define BORU_CORE_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Verify username/password via libpam.so.0 (dlopen). Returns 1 on auth success, 0 on failure. */
int boru_pam_verify(const char *username, const char *password);

/* Probe V4L2 device capability. Returns 0 on success, -1 on error. */
int boru_v4l2_probe(const char *dev_path, char *card_out, size_t card_cap,
                    int *is_capture_out, int *is_ir_fmt_out);

/* Capture a single grayscale frame from V4L2 device (MMAP with read() fallback).
 * Supports YUYV (Y plane), GREY, NV12/YU12, Y16, RGB24.
 * Returns 0 on success, negative error code on failure. */
int boru_v4l2_capture_gray(const char *dev_path, uint8_t *out_gray,
                           int max_w, int max_h,
                           int *out_w, int *out_h,
                           int timeout_ms);

/* Set socket permissions to 0660 and group ownership to 'wheel' if group exists.
 * Returns 0 on success, -1 on error. */
int boru_setup_wheel_socket(const char *sock_path);

/* Check SO_PEERCRED on Unix socket fd: returns 1 if peer is root or in 'wheel' group, else 0. */
int boru_peer_is_wheel_or_root(int sock_fd);

/* Advisory file lock via flock(2). lock_ex != 0 locks LOCK_EX, 0 unlocks LOCK_UN. */
int boru_flock_fd(int fd, int lock_ex);

/* Read a password line from TTY with ECHO disabled. Returns length >= 0, or -1 on error. */
int boru_read_password_tty(const char *prompt, char *out_buf, size_t cap);

/* Basic POSIX helpers avoiding excessive FFI surface in Rust. */
int boru_isatty_stdin(void);
uint32_t boru_get_uid(void);
uint32_t boru_get_euid(void);
uint32_t boru_get_gid(void);
void boru_sync(void);
int boru_kill_pid(int pid, int sig);
uint64_t boru_statvfs_avail_bytes(const char *path);
int boru_uname_info(char *sysname, size_t s_cap, char *release, size_t r_cap);

#ifdef __cplusplus
}
#endif

#endif /* BORU_CORE_FFI_H */
