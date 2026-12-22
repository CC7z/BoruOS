#ifndef BORU_AYAR_HW_BRIDGE_H
#define BORU_AYAR_HW_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define BORU_MAX_AUDIO_SINKS    16
#define BORU_MAX_AUDIO_SOURCES  16
#define BORU_MAX_SINK_INPUTS    32
#define BORU_MAX_AUDIO_CARDS    12
#define BORU_MAX_CARD_PROFILES  16

typedef struct BoruV4l2Device {
    char path[64];
    char name[128];
    char driver[64];
    char bus_info[64];
    int is_ir;
    int has_yuyv;
    int has_grey;
    int has_mjpeg;
} BoruV4l2Device;

typedef struct BoruV4l2Stream BoruV4l2Stream;

int boru_v4l2_list_devices(BoruV4l2Device *out, int max_count);
BoruV4l2Stream *boru_v4l2_stream_open(const char *dev_path, uint32_t req_w, uint32_t req_h);
int boru_v4l2_stream_grab_rgba(
    BoruV4l2Stream *stream,
    uint8_t *rgba_out,
    size_t max_bytes,
    uint32_t *out_w,
    uint32_t *out_h
);
void boru_v4l2_stream_close(BoruV4l2Stream *stream);

int boru_rfkill_set_type(uint8_t rf_type, uint8_t blocked);

int boru_statvfs_info(
    const char *mount_path,
    uint64_t *total_out,
    uint64_t *avail_out,
    uint64_t *free_out
);

int boru_uname_info(
    char *sysname,
    char *release,
    char *machine,
    char *nodename,
    size_t buf_len
);

typedef struct BoruAudioSink {
    uint32_t index;
    uint32_t card_index;
    char name[128];
    char description[192];
    char active_port[128];
    uint32_t volume_pct;
    float balance;
    int muted;
    int is_default;
} BoruAudioSink;

typedef struct BoruAudioSource {
    uint32_t index;
    uint32_t card_index;
    char name[128];
    char description[192];
    uint32_t volume_pct;
    int muted;
    int is_default;
} BoruAudioSource;

typedef struct BoruAudioSinkInput {
    uint32_t index;
    uint32_t sink_index;
    char app_name[128];
    char media_name[192];
    uint32_t volume_pct;
    int muted;
} BoruAudioSinkInput;

typedef struct BoruAudioCardProfile {
    char name[128];
    char description[192];
    int available;
} BoruAudioCardProfile;

typedef struct BoruAudioCard {
    uint32_t index;
    char name[128];
    char description[192];
    char active_profile[128];
    uint32_t profile_count;
    BoruAudioCardProfile profiles[BORU_MAX_CARD_PROFILES];
} BoruAudioCard;

typedef struct BoruAudioSnapshot {
    int connected;
    char default_sink[128];
    char default_source[128];
    uint32_t sink_count;
    BoruAudioSink sinks[BORU_MAX_AUDIO_SINKS];
    uint32_t source_count;
    BoruAudioSource sources[BORU_MAX_AUDIO_SOURCES];
    uint32_t sink_input_count;
    BoruAudioSinkInput sink_inputs[BORU_MAX_SINK_INPUTS];
    uint32_t card_count;
    BoruAudioCard cards[BORU_MAX_AUDIO_CARDS];
} BoruAudioSnapshot;

typedef struct BoruAudioClient BoruAudioClient;

BoruAudioClient *boru_audio_new(void);
void boru_audio_free(BoruAudioClient *client);
int boru_audio_is_connected(BoruAudioClient *client);
int boru_audio_get_snapshot(BoruAudioClient *client, BoruAudioSnapshot *out);

int boru_audio_set_sink_volume(BoruAudioClient *client, uint32_t idx, uint32_t pct, float balance);
int boru_audio_set_sink_mute(BoruAudioClient *client, uint32_t idx, int muted);
int boru_audio_set_default_sink(BoruAudioClient *client, const char *name);

int boru_audio_set_source_volume(BoruAudioClient *client, uint32_t idx, uint32_t pct);
int boru_audio_set_source_mute(BoruAudioClient *client, uint32_t idx, int muted);
int boru_audio_set_default_source(BoruAudioClient *client, const char *name);

int boru_audio_set_sink_input_volume(BoruAudioClient *client, uint32_t idx, uint32_t pct);
int boru_audio_set_sink_input_mute(BoruAudioClient *client, uint32_t idx, int muted);

int boru_audio_set_card_profile(BoruAudioClient *client, uint32_t card_idx, const char *profile_name);
int boru_audio_play_test_tone(BoruAudioClient *client, const char *sink_name, int channel);

#ifdef __cplusplus
}
#endif

#endif
