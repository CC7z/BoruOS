/* Clean C11 bridge for libvte-2.91-gtk4 (VTE4) used by BörüTerminal. */

#define _POSIX_C_SOURCE 200809L

#include <stddef.h>
#include <stdint.h>
#include <vte/vte.h>

/* PCRE2 flag values matching pcre2.h without requiring direct header coupling */
#define BORU_PCRE2_CASELESS  0x00000008u
#define BORU_PCRE2_MULTILINE 0x00000400u

typedef void (*BoruSpawnedCb)(int pid, const char *err_msg, void *user_data);
typedef void (*BoruTitleCb)(void *user_data);
typedef void (*BoruChildExitedCb)(int status, void *user_data);
typedef void (*BoruDestroyCb)(void *user_data);

typedef struct {
    BoruSpawnedCb cb;
    BoruDestroyCb destroy;
    void *user_data;
} BoruSpawnCtx;

typedef struct {
    BoruTitleCb cb;
    BoruDestroyCb destroy;
    void *user_data;
} BoruTitleCtx;

typedef struct {
    BoruChildExitedCb cb;
    BoruDestroyCb destroy;
    void *user_data;
} BoruExitCtx;

static void boru_spawn_trampoline(VteTerminal *terminal,
                                  GPid pid,
                                  GError *error,
                                  gpointer user_data) {
    (void)terminal;
    BoruSpawnCtx *ctx = (BoruSpawnCtx *)user_data;
    if (!ctx) {
        return;
    }
    if (ctx->cb) {
        ctx->cb((int)pid, error ? error->message : NULL, ctx->user_data);
    }
    if (ctx->destroy) {
        ctx->destroy(ctx->user_data);
    }
    g_free(ctx);
}

static void boru_title_trampoline(VteTerminal *terminal, gpointer user_data) {
    (void)terminal;
    BoruTitleCtx *ctx = (BoruTitleCtx *)user_data;
    if (ctx && ctx->cb) {
        ctx->cb(ctx->user_data);
    }
}

static void boru_title_destroy(gpointer user_data, GClosure *closure) {
    (void)closure;
    BoruTitleCtx *ctx = (BoruTitleCtx *)user_data;
    if (!ctx) {
        return;
    }
    if (ctx->destroy) {
        ctx->destroy(ctx->user_data);
    }
    g_free(ctx);
}

static void boru_exit_trampoline(VteTerminal *terminal, gint status, gpointer user_data) {
    (void)terminal;
    BoruExitCtx *ctx = (BoruExitCtx *)user_data;
    if (ctx && ctx->cb) {
        ctx->cb((int)status, ctx->user_data);
    }
}

static void boru_exit_destroy(gpointer user_data, GClosure *closure) {
    (void)closure;
    BoruExitCtx *ctx = (BoruExitCtx *)user_data;
    if (!ctx) {
        return;
    }
    if (ctx->destroy) {
        ctx->destroy(ctx->user_data);
    }
    g_free(ctx);
}

GtkWidget *boru_vte_new(void) {
    GtkWidget *w = vte_terminal_new();
    VteTerminal *t = VTE_TERMINAL(w);
    vte_terminal_set_scroll_on_output(t, FALSE);
    vte_terminal_set_scroll_on_keystroke(t, TRUE);
    vte_terminal_set_mouse_autohide(t, TRUE);
    vte_terminal_set_allow_hyperlink(t, TRUE);
    vte_terminal_set_clear_background(t, TRUE);
    vte_terminal_set_audible_bell(t, FALSE);
    vte_terminal_set_bold_is_bright(t, TRUE);
    return w;
}

void boru_vte_set_font(GtkWidget *w, const char *family, double size_pt) {
    if (!w || !family) {
        return;
    }
    PangoFontDescription *desc = pango_font_description_new();
    pango_font_description_set_family(desc, family);
    pango_font_description_set_size(desc, (gint)(size_pt * (double)PANGO_SCALE));
    vte_terminal_set_font(VTE_TERMINAL(w), desc);
    pango_font_description_free(desc);
}

void boru_vte_set_colors(GtkWidget *w,
                         const char *fg_hex,
                         const char *bg_hex,
                         double bg_alpha,
                         const char *cursor_hex,
                         const char *const *palette16) {
    if (!w || !fg_hex || !bg_hex || !cursor_hex || !palette16) {
        return;
    }
    GdkRGBA fg = {0};
    GdkRGBA bg = {0};
    GdkRGBA cur = {0};
    GdkRGBA pal[16];

    gdk_rgba_parse(&fg, fg_hex);
    gdk_rgba_parse(&bg, bg_hex);
    bg.alpha = (float)CLAMP(bg_alpha, 0.1, 1.0);
    gdk_rgba_parse(&cur, cursor_hex);

    for (size_t i = 0; i < 16; ++i) {
        gdk_rgba_parse(&pal[i], palette16[i] ? palette16[i] : "#F2E6D8");
    }

    VteTerminal *t = VTE_TERMINAL(w);
    vte_terminal_set_colors(t, &fg, &bg, pal, 16);
    vte_terminal_set_color_cursor(t, &cur);
}

void boru_vte_set_cursor_shape(GtkWidget *w, int shape_idx) {
    if (!w) {
        return;
    }
    VteCursorShape shape = VTE_CURSOR_SHAPE_BLOCK;
    if (shape_idx == 1) {
        shape = VTE_CURSOR_SHAPE_IBEAM;
    } else if (shape_idx == 2) {
        shape = VTE_CURSOR_SHAPE_UNDERLINE;
    }
    vte_terminal_set_cursor_shape(VTE_TERMINAL(w), shape);
}

void boru_vte_set_scrollback(GtkWidget *w, long lines) {
    if (!w) {
        return;
    }
    vte_terminal_set_scrollback_lines(VTE_TERMINAL(w), (glong)lines);
}

void boru_vte_spawn_async(GtkWidget *w,
                          const char *cwd,
                          char *const *argv,
                          char *const *envv,
                          BoruSpawnedCb on_spawned,
                          BoruDestroyCb destroy,
                          void *user_data) {
    if (!w || !argv) {
        if (on_spawned) {
            on_spawned(-1, "Geçersiz başlatma argümanı", user_data);
        }
        if (destroy) {
            destroy(user_data);
        }
        return;
    }
    BoruSpawnCtx *ctx = g_new0(BoruSpawnCtx, 1);
    ctx->cb = on_spawned;
    ctx->destroy = destroy;
    ctx->user_data = user_data;

    vte_terminal_spawn_async(
        VTE_TERMINAL(w),
        VTE_PTY_DEFAULT,
        cwd,
        (char **)argv,
        (char **)envv,
        G_SPAWN_SEARCH_PATH,
        NULL,
        NULL,
        NULL,
        -1,
        NULL,
        boru_spawn_trampoline,
        ctx
    );
}

void boru_vte_feed_child(GtkWidget *w, const char *data, size_t len) {
    if (!w || !data || len == 0) {
        return;
    }
    vte_terminal_feed_child(VTE_TERMINAL(w), data, (gssize)len);
}

void boru_vte_copy(GtkWidget *w) {
    if (!w) {
        return;
    }
    vte_terminal_copy_clipboard_format(VTE_TERMINAL(w), VTE_FORMAT_TEXT);
}

void boru_vte_paste(GtkWidget *w) {
    if (!w) {
        return;
    }
    vte_terminal_paste_clipboard(VTE_TERMINAL(w));
}

void boru_vte_reset(GtkWidget *w, int clear_history) {
    if (!w) {
        return;
    }
    vte_terminal_reset(VTE_TERMINAL(w), TRUE, clear_history != 0);
}

char *boru_vte_get_title(GtkWidget *w) {
    if (!w) {
        return NULL;
    }
    const char *t = vte_terminal_get_window_title(VTE_TERMINAL(w));
    return t ? g_strdup(t) : NULL;
}

char *boru_vte_get_cwd_uri(GtkWidget *w) {
    if (!w) {
        return NULL;
    }
    const char *uri = vte_terminal_get_current_directory_uri(VTE_TERMINAL(w));
    return uri ? g_strdup(uri) : NULL;
}

void boru_vte_free_str(char *s) {
    if (s) {
        g_free(s);
    }
}

int boru_vte_search_set_pattern(GtkWidget *w, const char *pattern, int case_sensitive) {
    if (!w) {
        return 0;
    }
    VteTerminal *t = VTE_TERMINAL(w);
    if (!pattern || pattern[0] == '\0') {
        vte_terminal_search_set_regex(t, NULL, 0);
        return 1;
    }
    guint32 flags = VTE_REGEX_FLAGS_DEFAULT | BORU_PCRE2_MULTILINE;
    if (!case_sensitive) {
        flags |= BORU_PCRE2_CASELESS;
    }
    GError *err = NULL;
    VteRegex *rx = vte_regex_new_for_search(pattern, -1, flags, &err);
    if (!rx) {
        if (err) {
            g_error_free(err);
        }
        vte_terminal_search_set_regex(t, NULL, 0);
        return 0;
    }
    vte_terminal_search_set_regex(t, rx, 0);
    vte_terminal_search_set_wrap_around(t, TRUE);
    vte_regex_unref(rx);
    return 1;
}

int boru_vte_search_find_prev(GtkWidget *w) {
    if (!w) {
        return 0;
    }
    return vte_terminal_search_find_previous(VTE_TERMINAL(w)) ? 1 : 0;
}

int boru_vte_search_find_next(GtkWidget *w) {
    if (!w) {
        return 0;
    }
    return vte_terminal_search_find_next(VTE_TERMINAL(w)) ? 1 : 0;
}

void boru_vte_setup_url_matches(GtkWidget *w) {
    if (!w) {
        return;
    }
    VteTerminal *t = VTE_TERMINAL(w);
    static const char *const PATTERNS[] = {
        "(https?|ftp|file)://[^[:space:]'\"<>()\\[\\]{}]+",
        "(?<![A-Za-z0-9_])(/[A-Za-z0-9._~:@%+\\-]+(?:/[A-Za-z0-9._~:@%+\\-]+)+)",
        NULL,
    };
    for (size_t i = 0; PATTERNS[i] != NULL; ++i) {
        GError *err = NULL;
        VteRegex *rx = vte_regex_new_for_match(PATTERNS[i], -1, VTE_REGEX_FLAGS_DEFAULT | BORU_PCRE2_MULTILINE, &err);
        if (rx) {
            int tag = vte_terminal_match_add_regex(t, rx, 0);
            if (tag >= 0) {
                vte_terminal_match_set_cursor_name(t, tag, "pointer");
            }
            vte_regex_unref(rx);
        } else if (err) {
            g_error_free(err);
        }
    }
}

char *boru_vte_check_link_at(GtkWidget *w, double x, double y) {
    if (!w) {
        return NULL;
    }
    VteTerminal *t = VTE_TERMINAL(w);
    char *hyperlink = vte_terminal_check_hyperlink_at(t, x, y);
    if (hyperlink && hyperlink[0] != '\0') {
        return hyperlink;
    }
    if (hyperlink) {
        g_free(hyperlink);
    }
    int tag = 0;
    return vte_terminal_check_match_at(t, x, y, &tag);
}

void boru_vte_connect_title_changed(GtkWidget *w,
                                    BoruTitleCb cb,
                                    BoruDestroyCb destroy,
                                    void *user_data) {
    if (!w || !cb) {
        if (destroy) {
            destroy(user_data);
        }
        return;
    }
    BoruTitleCtx *ctx = g_new0(BoruTitleCtx, 1);
    ctx->cb = cb;
    ctx->destroy = destroy;
    ctx->user_data = user_data;
    g_signal_connect_data(
        G_OBJECT(w),
        "window-title-changed",
        G_CALLBACK(boru_title_trampoline),
        ctx,
        boru_title_destroy,
        0
    );
}

void boru_vte_connect_child_exited(GtkWidget *w,
                                   BoruChildExitedCb cb,
                                   BoruDestroyCb destroy,
                                   void *user_data) {
    if (!w || !cb) {
        if (destroy) {
            destroy(user_data);
        }
        return;
    }
    BoruExitCtx *ctx = g_new0(BoruExitCtx, 1);
    ctx->cb = cb;
    ctx->destroy = destroy;
    ctx->user_data = user_data;
    g_signal_connect_data(
        G_OBJECT(w),
        "child-exited",
        G_CALLBACK(boru_exit_trampoline),
        ctx,
        boru_exit_destroy,
        0
    );
}
