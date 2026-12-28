//! Görü GTK4 v2.0 UI — translucent sidebar with connected active tab, floating 20px sheet,
//! interactive pan/zoom image stage, Apple Live Photo inline player, custom knobless-bar video OSD,
//! collapsible thumbnail filmstrip, EXIF/HDR inspector drawer, and single/batch converter.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::helpers::{copy_text_to_clipboard, format_bytes, send_to_borudrop, spawn_detached};
use boru_ui_rs::BoruWindowShell;
use gtk4::gdk::{self, Key, MemoryFormat, MemoryTexture, ModifierType};
use gtk4::gio;
use gtk4::glib;
use gtk4::pango::EllipsizeMode;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Application, Box as GtkBox, Button, ContentFit, DropTarget,
    EventControllerKey, EventControllerScroll, EventControllerScrollFlags, FileDialog,
    GestureClick, GestureDrag, Label, ListBox, ListBoxRow, MediaFile, Orientation, Overlay,
    Picture, PolicyType, ProgressBar, Revealer, RevealerTransitionType, Scale, ScrolledWindow,
    SelectionMode, Stack, StackTransitionType, Switch,
};
use image::{DynamicImage, RgbaImage};

use crate::converter::{convert_single, ConvertCategory, ConvertOptions, ConvertResult, ConvertTarget};
use crate::decoder::{
    decode_fast_preview, decode_image_full, generate_thumbnail, save_transformed_image,
    transcode_video_preview, DecodedImage, ImageTransform,
};
use crate::formats::{
    codec_capabilities, discover_media, format_duration, home_dir, is_supported_media, MediaItem,
    SidebarFilter,
};
use crate::metadata::{read_metadata, MediaMetadata};

enum BgMsg {
    DecodeReady {
        gen: u64,
        item_path: PathBuf,
        result: Result<DecodedImage, String>,
    },
    MetadataReady {
        gen: u64,
        meta: Box<MediaMetadata>,
    },
    ThumbReady {
        dir_gen: u64,
        path: PathBuf,
        thumb_path: PathBuf,
    },
    VideoPreviewReady {
        gen: u64,
        preview_path: PathBuf,
        speed: f64,
        was_fallback: bool,
    },
    VideoPreviewFailed {
        gen: u64,
        err: String,
    },
    ConvertItemDone {
        job_gen: u64,
        idx: usize,
        total: usize,
        result: Result<ConvertResult, String>,
    },
    ConvertFinished {
        job_gen: u64,
        ok_count: usize,
        err_count: usize,
        last_dir: Option<PathBuf>,
    },
}

struct ConvertQueueItem {
    path: PathBuf,
    status: String,
    status_cls: &'static str,
    live_video: Option<PathBuf>,
}

struct AppState {
    folder: PathBuf,
    all_items: Vec<MediaItem>,
    filtered_indices: Vec<usize>,
    current_filtered_pos: Option<usize>,
    active_filter: SidebarFilter,
    in_converter: bool,

    // Active media state
    load_gen: u64,
    dir_gen: u64,
    current_image: Option<DynamicImage>,
    current_is_preview: bool,
    current_decode_label: String,
    current_meta: Option<MediaMetadata>,
    transform: ImageTransform,
    fit_mode: bool,
    zoom_pct: f64,

    // Animated GIF / WebP state
    anim_frames: Option<Vec<(RgbaImage, u32)>>,
    anim_idx: usize,
    anim_playing: bool,
    anim_gen: u64,

    // Video / Live Photo state
    live_active: bool,
    video_speed: f64,
    video_fallback_attempted: bool,
    video_loop: bool,
    video_muted: bool,
    video_volume: f64,
    seek_guard: bool,
    fullscreen: bool,

    // Thumbnails
    thumb_widgets: HashMap<PathBuf, Picture>,

    // Converter state
    conv_batch_mode: bool,
    conv_queue: Vec<ConvertQueueItem>,
    conv_category: ConvertCategory,
    conv_target: ConvertTarget,
    conv_quality: u8,
    conv_max_width: Option<u32>,
    conv_preserve_exif: bool,
    conv_strip_gps: bool,
    conv_hdr_to_sdr: bool,
    conv_output_dir: Option<PathBuf>,
    conv_last_output_dir: Option<PathBuf>,
    conv_running: bool,
    conv_job_gen: u64,

    tx: mpsc::Sender<BgMsg>,
}

#[derive(Clone)]
struct UiRefs {
    shell: BoruWindowShell,
    state: Rc<RefCell<AppState>>,
    sidebar: GtkBox,
    main_stack: Stack,
    albums: Rc<RefCell<crate::gallery::Albums>>,
    album_gen: Rc<Cell<u64>>,
    album_list: GtkBox,
    gallery_grid: gtk4::FlowBox,
    album_title: Label,
    more: Button,
    gallery_scroll: ScrolledWindow,
    gallery_items: Rc<RefCell<Vec<MediaItem>>>,

    // Sidebar nav buttons & count labels
    nav_all: Button,
    nav_photos: Button,
    nav_videos: Button,
    nav_apple: Button,
    nav_conv: Button,
    cnt_all: Label,
    cnt_photos: Label,
    cnt_videos: Label,
    cnt_apple: Label,
    cnt_conv: Label,

    // Top bar
    lbl_index: Label,
    lbl_filename: Label,
    badges_box: GtkBox,
    photo_tools_box: GtkBox,
    dirty_tools_box: GtkBox,
    btn_fit: Button,
    btn_100: Button,
    zoom_scale: Scale,
    lbl_zoom: Label,
    btn_live: Button,
    btn_raw_mode: Button,
    btn_filmstrip_toggle: Button,
    btn_info_toggle: Button,
    btn_fullscreen: Button,
    btn_mpv: Button,
    btn_drop: Button,

    // Stage
    stage_stack: Stack,
    photo_scroll: ScrolledWindow,
    photo_picture: Picture,
    anim_pill: Button,
    live_picture: Picture,
    video_picture: Picture,
    video_osd: GtkBox,
    media_stream: MediaFile,
    live_stream: MediaFile,
    btn_play: Button,
    seek_scale: Scale,
    lbl_time: Label,
    btn_loop: Button,
    speed_btns: Vec<(f64, Button)>,
    btn_mute: Button,
    vol_scale: Scale,
    lbl_error_title: Label,
    lbl_error_detail: Label,

    // Drawers
    info_revealer: Revealer,
    info_content: GtkBox,
    filmstrip_revealer: Revealer,
    filmstrip_box: GtkBox,

    // Converter widgets
    seg_single: Button,
    seg_batch: Button,
    conv_queue_list: ListBox,
    cat_photo_btn: Button,
    cat_video_btn: Button,
    cat_audio_btn: Button,
    target_box: GtkBox,
    conv_quality_scale: Scale,
    conv_quality_lbl: Label,
    resize_box: GtkBox,
    sw_exif: Switch,
    sw_strip_gps: Switch,
    sw_hdr_sdr: Switch,
    hdr_row: GtkBox,
    resize_section: GtkBox,
    lbl_conv_out_dir: Label,
    btn_conv_start: Button,
    btn_conv_open_out: Button,
    conv_progress: ProgressBar,
    lbl_conv_status: Label,

    zoom_guard: Rc<Cell<bool>>,
}

impl UiRefs {
    fn current_item(&self) -> Option<MediaItem> {
        let st = self.state.borrow();
        let pos = st.current_filtered_pos?;
        let idx = *st.filtered_indices.get(pos)?;
        st.all_items.get(idx).cloned()
    }

    fn stop_streams(&self) {
        self.media_stream.pause();
        self.media_stream.clear();
        self.live_stream.pause();
        self.live_stream.clear();
        let mut st = self.state.borrow_mut();
        st.live_active = false;
        st.anim_gen = st.anim_gen.wrapping_add(1);
        st.anim_frames = None;
        self.btn_live.remove_css_class("boru-kg-live-pill-active");
    }

    fn update_nav_active(&self) {
        let st = self.state.borrow();
        let active_filter = st.active_filter;
        let in_conv = st.in_converter;
        let all_n = st.all_items.len();
        let ph_n = st.all_items.iter().filter(|i| i.kind.is_photo()).count();
        let vd_n = st.all_items.iter().filter(|i| i.kind.is_video()).count();
        let ap_n = st
            .all_items
            .iter()
            .filter(|i| i.is_apple || i.is_raw || i.live_video.is_some())
            .count();
        let q_n = st.conv_queue.len();
        drop(st);

        self.cnt_all.set_label(&all_n.to_string());
        self.cnt_photos.set_label(&ph_n.to_string());
        self.cnt_videos.set_label(&vd_n.to_string());
        self.cnt_apple.set_label(&ap_n.to_string());
        self.cnt_conv.set_label(&q_n.to_string());

        for (btn, active) in [
            (&self.nav_all, !in_conv && active_filter == SidebarFilter::All),
            (&self.nav_photos, !in_conv && active_filter == SidebarFilter::Photos),
            (&self.nav_videos, !in_conv && active_filter == SidebarFilter::Videos),
            (&self.nav_apple, !in_conv && active_filter == SidebarFilter::AppleAndRaw),
            (&self.nav_conv, in_conv),
        ] {
            if active {
                btn.add_css_class("boru-nav-item-active");
            } else {
                btn.remove_css_class("boru-nav-item-active");
            }
        }
        self.main_stack
            .set_visible_child_name(if in_conv { "converter" } else { "viewer" });
    }

    fn open_target(&self, target: &Path) {
        let (folder, items, sel_idx) = discover_media(target);
        {
            let mut st = self.state.borrow_mut();
            st.folder = folder;
            st.all_items = items;
            st.active_filter = SidebarFilter::All;
            st.in_converter = false;
            st.dir_gen = st.dir_gen.wrapping_add(1);
            st.filtered_indices = (0..st.all_items.len()).collect();
            st.current_filtered_pos = if st.filtered_indices.is_empty() {
                None
            } else {
                Some(sel_idx.unwrap_or(0))
            };
        }
        self.update_nav_active();
        self.rebuild_filmstrip();
        self.load_current();
    }

    fn scan_albums(&self, show:bool) {
        let ui=self.clone();
        let generation=self.album_gen.get().wrapping_add(1);
        self.album_gen.set(generation);
        if show {
            self.main_stack.set_visible_child_name("gallery");
            self.album_title.set_label("Albümler taranıyor…");
        }
        glib::spawn_future_local(async move {
            let Ok(albums)=gio::spawn_blocking(||crate::gallery::scan(&home_dir())).await else {return};
            if ui.album_gen.get()!=generation{return;}
            while let Some(child)=ui.album_list.first_child(){ui.album_list.remove(&child);}
            for (folder,items) in &albums {
                let label=folder.strip_prefix(home_dir()).unwrap_or(folder).to_string_lossy();
                let b=Button::with_label(&format!("{}  ·  {}",if label.is_empty(){"Ev"}else{&label},items.len()));
                b.add_css_class("boru-nav-item");
                if let Some(l)=b.child().and_then(|w|w.downcast::<Label>().ok()){
                    l.set_ellipsize(EllipsizeMode::Start);
                    l.set_xalign(0.0);
                }
                b.set_tooltip_text(Some(&folder.to_string_lossy()));
                let u=ui.clone();
                let path=folder.clone();
                b.connect_clicked(move |_|u.browse(Some(&path),SidebarFilter::All));
                ui.album_list.append(&b);
            }
            ui.albums.replace(albums);
            if show && ui.main_stack.visible_child_name().as_deref()==Some("gallery"){ui.browse(None,SidebarFilter::All);}
        });
    }

    fn browse(&self,folder:Option<&Path>,filter:SidebarFilter) {
        self.stop_streams();
        let albums=self.albums.borrow();
        let mut items:Vec<_>=albums.iter().filter(|(p,_)|folder.is_none_or(|f|f==p.as_path()))
            .flat_map(|(_,v)|v.iter()).filter(|item|filter.matches(item)).cloned().collect();
        items.reverse();
        let name=folder.and_then(|p|p.file_name()).and_then(|s|s.to_str()).unwrap_or("Tüm albümler");
        self.album_title.set_label(&format!("{name}  ·  {}",items.len()));
        self.gallery_items.replace(items);
        while let Some(child)=self.gallery_grid.first_child(){self.gallery_grid.remove(&child);}
        self.gallery_scroll.vadjustment().set_value(0.0);
        self.state.borrow_mut().in_converter=false;
        self.state.borrow_mut().active_filter=filter;
        self.update_nav_active();
        self.main_stack.set_visible_child_name("gallery");
        let all=albums.values().flatten();
        self.cnt_all.set_label(&all.clone().count().to_string());
        self.cnt_photos.set_label(&all.clone().filter(|i|i.kind.is_photo()).count().to_string());
        self.cnt_videos.set_label(&all.clone().filter(|i|i.kind.is_video()).count().to_string());
        self.cnt_apple.set_label(&all.filter(|i|SidebarFilter::AppleAndRaw.matches(i)).count().to_string());
        self.append_photos(0);
    }

    fn append_photos(&self,start:usize){
        let items=self.gallery_items.borrow();
        let mut jobs=Vec::new();
        for item in items.iter().skip(start).take(60){
            let pic=Picture::new();
            pic.set_content_fit(ContentFit::Cover);
            pic.set_size_request(144,128);
            let button=Button::new();
            button.add_css_class("photo");
            button.set_tooltip_text(Some(&item.path.to_string_lossy()));
            button.set_child(Some(&pic));
            let ui=self.clone();
            let path=item.path.clone();
            button.connect_clicked(move |_|ui.open_target(&path));
            self.gallery_grid.insert(&button,-1);
            jobs.push((item.clone(),pic.downgrade()));
        }
        self.more.set_visible(items.len()>start+jobs.len());
        glib::spawn_future_local(async move {
            for (item,pic) in jobs {
                if pic.upgrade().is_none(){break}
                if let Ok(Some(path))=gio::spawn_blocking(move ||generate_thumbnail(&item)).await{
                    if let Some(p)=pic.upgrade(){p.set_filename(Some(path));}
                }
            }
        });
    }

    fn transfer_current(&self,moving:bool){
        let Some(item)=self.current_item() else{return};
        let dlg=FileDialog::builder().title(if moving{"Taşınacak albüm"}else{"Kopyalanacak albüm"}).build();
        let ui=self.clone();
        dlg.select_folder(Some(&self.shell.window),gio::Cancellable::NONE,move|result|{
            let Some(dir)=result.ok().and_then(|f|f.path()) else{return};
            let source=item.path.clone();
            glib::spawn_future_local(async move {
                match gio::spawn_blocking(move||crate::gallery::transfer(&item,&dir,moving)).await {
                    Ok(Ok(()))=>{
                        if moving && ui.current_item().is_some_and(|i|i.path==source){
                            if let Some(folder)=source.parent(){ui.open_target(folder);}
                        }
                        ui.scan_albums(false);
                        ui.shell.show_toast(if moving{"Taşındı"}else{"Kopyalandı"},"ok");
                    },
                    Ok(Err(e))=>ui.shell.show_toast(&e,"warn"),
                    Err(_)=>ui.shell.show_toast("Dosya aktarılamadı","warn"),
                }
            });
        });
    }
    fn navigate_delta(&self, delta: isize) {
        let next_pos = {
            let st = self.state.borrow();
            let len = st.filtered_indices.len();
            if len == 0 {
                return;
            }
            let cur = st.current_filtered_pos.unwrap_or(0) as isize;
            Some((cur + delta).rem_euclid(len as isize) as usize)
        };
        if let Some(p) = next_pos {
            self.state.borrow_mut().current_filtered_pos = Some(p);
            self.highlight_filmstrip_active();
            self.load_current();
        }
    }

    fn load_current(&self) {
        self.stop_streams();
        let Some(item) = self.current_item() else {
            self.lbl_index.set_label("0 / 0");
            self.lbl_filename.set_label("Medya bulunamadı");
            self.clear_badges();
            self.photo_tools_box.set_visible(false);
            self.dirty_tools_box.set_visible(false);
            self.btn_live.set_visible(false);
            self.btn_raw_mode.set_visible(false);
            self.btn_mpv.set_sensitive(false);
            self.btn_drop.set_sensitive(false);
            let folder_name = self.state.borrow().folder.display().to_string();
            self.shell.set_header_title("Görü", &folder_name);
            self.stage_stack.set_visible_child_name("empty");
            self.render_inspector(None);
            return;
        };

        let (pos_1, total, gen, tx) = {
            let mut st = self.state.borrow_mut();
            st.load_gen = st.load_gen.wrapping_add(1);
            st.current_image = None;
            st.current_is_preview = false;
            st.current_decode_label.clear();
            st.current_meta = None;
            st.transform.reset();
            st.fit_mode = true;
            st.zoom_pct = 100.0;
            st.video_speed = 1.0;
            st.video_fallback_attempted = false;
            (
                st.current_filtered_pos.unwrap_or(0) + 1,
                st.filtered_indices.len(),
                st.load_gen,
                st.tx.clone(),
            )
        };

        self.lbl_index.set_label(&format!("{pos_1} / {total}"));
        self.lbl_filename.set_label(&item.name);
        self.shell.set_header_title("Görü", &item.name);
        self.btn_mpv.set_sensitive(true);
        self.btn_drop.set_sensitive(true);
        self.dirty_tools_box.set_visible(false);
        self.btn_live.set_visible(item.is_live_photo());
        self.btn_raw_mode.set_visible(item.is_raw);
        self.btn_raw_mode.set_label("Hızlı Önizleme");
        self.anim_pill.set_visible(false);
        self.update_speed_buttons(1.0);
        self.refresh_badges(&item, None);
        self.highlight_filmstrip_active();

        // Spawn metadata reader (fast headers + optional ffprobe)
        {
            let it_c = item.clone();
            let tx_c = tx.clone();
            thread::spawn(move || {
                let meta = read_metadata(&it_c, true);
                let _ = tx_c.send(BgMsg::MetadataReady { gen, meta: Box::new(meta) });
            });
        }

        if item.kind.is_video() {
            self.photo_tools_box.set_visible(false);
            self.stage_stack.set_visible_child_name("video");
            self.live_picture.set_visible(false);
            self.video_picture.set_visible(true);
            self.video_osd.set_visible(true);
            self.media_stream.set_loop(self.state.borrow().video_loop);
            self.media_stream.set_muted(self.state.borrow().video_muted);
            self.media_stream.set_volume(self.state.borrow().video_volume);
            self.media_stream.set_filename(Some(&item.path));
            self.media_stream.play();
            self.btn_play.set_label("⏸");
            return;
        }

        // Photo stage
        self.photo_tools_box.set_visible(true);
        self.stage_stack.set_visible_child_name("photo");
        self.photo_picture.set_paintable(Option::<&gdk::Paintable>::None);
        self.live_picture.set_visible(false);

        // Two-stage decode: show fast embedded preview instantly for RAW files
        if item.is_raw {
            if let Some(prev) = decode_fast_preview(&item.path) {
                self.state.borrow_mut().current_image = Some(prev.image.clone());
                self.state.borrow_mut().current_is_preview = true;
                self.state.borrow_mut().current_decode_label = prev.source_label;
                self.btn_raw_mode.set_label("RAW Önizleme");
                self.render_photo();
            }
        }

        let path_c = item.path.clone();
        let tx_d = tx;
        thread::spawn(move || {
            let result = decode_image_full(&path_c);
            let _ = tx_d.send(BgMsg::DecodeReady {
                gen,
                item_path: path_c,
                result,
            });
        });
    }

    fn render_photo(&self) {
        let (img_opt, transform, fit, zoom_pct) = {
            let st = self.state.borrow();
            (st.current_image.clone(), st.transform, st.fit_mode, st.zoom_pct)
        };
        let Some(base_img) = img_opt else { return };
        let transformed = transform.apply(&base_img);
        let rgba = transformed.to_rgba8();
        let (w, h) = (rgba.width() as i32, rgba.height() as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        let bytes = glib::Bytes::from_owned(rgba.into_raw());
        let tex = MemoryTexture::new(w, h, MemoryFormat::R8g8b8a8, &bytes, (w * 4) as usize);
        self.photo_picture.set_paintable(Some(&tex));

        if fit {
            self.photo_picture.set_content_fit(ContentFit::Contain);
            self.photo_picture.set_can_shrink(true);
            self.photo_picture.set_size_request(-1, -1);
            self.photo_picture.set_hexpand(true);
            self.photo_picture.set_vexpand(true);
            let computed = self.estimate_fit_pct(w, h);
            self.zoom_guard.set(true);
            self.zoom_scale.set_value(computed.clamp(10.0, 400.0));
            self.zoom_guard.set(false);
            self.lbl_zoom.set_label(&format!("{computed:.0}%"));
            self.btn_fit.add_css_class("boru-seg-btn-active");
            self.btn_100.remove_css_class("boru-seg-btn-active");
        } else {
            let sw = ((w as f64) * zoom_pct / 100.0).round().max(16.0) as i32;
            let sh = ((h as f64) * zoom_pct / 100.0).round().max(16.0) as i32;
            self.photo_picture.set_content_fit(ContentFit::Contain);
            self.photo_picture.set_can_shrink(true);
            self.photo_picture.set_hexpand(false);
            self.photo_picture.set_vexpand(false);
            self.photo_picture.set_size_request(sw, sh);
            self.zoom_guard.set(true);
            self.zoom_scale.set_value(zoom_pct.clamp(10.0, 400.0));
            self.zoom_guard.set(false);
            self.lbl_zoom.set_label(&format!("{zoom_pct:.0}%"));
            self.btn_fit.remove_css_class("boru-seg-btn-active");
            if (zoom_pct - 100.0).abs() < 0.5 {
                self.btn_100.add_css_class("boru-seg-btn-active");
            } else {
                self.btn_100.remove_css_class("boru-seg-btn-active");
            }
        }

        self.dirty_tools_box.set_visible(!transform.is_identity());
    }

    fn estimate_fit_pct(&self, w: i32, h: i32) -> f64 {
        let vw = self.photo_scroll.width() as f64;
        let vh = self.photo_scroll.height() as f64;
        if vw < 32.0 || vh < 32.0 || w <= 0 || h <= 0 {
            return 100.0;
        }
        ((vw / w as f64).min(vh / h as f64) * 100.0).clamp(5.0, 100.0)
    }

    fn set_zoom_pct(&self, pct: f64) {
        let clamped = pct.clamp(10.0, 800.0);
        {
            let mut st = self.state.borrow_mut();
            st.fit_mode = false;
            st.zoom_pct = clamped;
        }
        self.render_photo();
    }

    fn set_fit_mode(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.fit_mode = true;
            st.zoom_pct = 100.0;
        }
        self.render_photo();
    }

    fn start_anim_timer(&self) {
        let anim_gen = {
            let mut st = self.state.borrow_mut();
            st.anim_gen = st.anim_gen.wrapping_add(1);
            st.anim_idx = 0;
            st.anim_playing = true;
            st.anim_gen
        };
        self.schedule_next_anim_frame(anim_gen);
    }

    fn schedule_next_anim_frame(&self, gen: u64) {
        let delay_ms = {
            let st = self.state.borrow();
            if st.anim_gen != gen || !st.anim_playing || st.live_active {
                return;
            }
            let Some(frames) = &st.anim_frames else { return };
            frames.get(st.anim_idx).map(|(_, ms)| *ms).unwrap_or(80)
        };
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(delay_ms as u64), move || {
            let frame_opt = {
                let mut st = ui.state.borrow_mut();
                if st.anim_gen != gen || !st.anim_playing || st.live_active {
                    return;
                }
                let (next_idx, frame_rgba) = {
                    let Some(frames) = &st.anim_frames else { return };
                    if frames.is_empty() {
                        return;
                    }
                    let ni = (st.anim_idx + 1) % frames.len();
                    (ni, frames[ni].0.clone())
                };
                st.anim_idx = next_idx;
                let img = DynamicImage::ImageRgba8(frame_rgba);
                Some(st.transform.apply(&img))
            };
            if let Some(img) = frame_opt {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width() as i32, rgba.height() as i32);
                let bytes = glib::Bytes::from_owned(rgba.into_raw());
                let tex = MemoryTexture::new(w, h, MemoryFormat::R8g8b8a8, &bytes, (w * 4) as usize);
                ui.photo_picture.set_paintable(Some(&tex));
            }
            ui.schedule_next_anim_frame(gen);
        });
    }

    fn toggle_live_photo(&self) {
        let Some(item) = self.current_item() else { return };
        let Some(mov_path) = item.live_video else { return };
        let now_active = {
            let mut st = self.state.borrow_mut();
            st.live_active = !st.live_active;
            st.live_active
        };
        if now_active {
            self.btn_live.add_css_class("boru-kg-live-pill-active");
            self.live_picture.set_visible(true);
            self.photo_scroll.set_visible(false);
            self.live_stream.set_loop(true);
            self.live_stream.set_muted(false);
            self.live_stream.set_filename(Some(&mov_path));
            self.live_stream.play();
        } else {
            self.btn_live.remove_css_class("boru-kg-live-pill-active");
            self.live_stream.pause();
            self.live_stream.clear();
            self.live_picture.set_visible(false);
            self.photo_scroll.set_visible(true);
        }
    }

    fn save_current_transform(&self, save_as: bool) {
        let (item_opt, img_opt, transform) = {
            let st = self.state.borrow();
            (self.current_item(), st.current_image.clone(), st.transform)
        };
        let (Some(item), Some(img)) = (item_opt, img_opt) else { return };
        if transform.is_identity() && !save_as {
            return;
        }
        if !save_as {
            match save_transformed_image(&img, transform, &item.path, 92) {
                Ok(()) => {
                    let applied = transform.apply(&img);
                    let mut st = self.state.borrow_mut();
                    st.current_image = Some(applied);
                    st.transform.reset();
                    drop(st);
                    self.render_photo();
                    self.shell.show_toast("Dönüşüm diske kaydedildi.", "ok");
                }
                Err(e) => self.shell.show_toast(&format!("Kaydetme hatası: {e}"), "danger"),
            }
            return;
        }

        let dlg = FileDialog::builder()
            .title("Farklı Kaydet")
            .initial_name(format!("duzenlenmis_{}", item.name))
            .build();
        let ui = self.clone();
        dlg.save(Some(&self.shell.window), gio::Cancellable::NONE, move |res| {
            if let Ok(file) = res {
                if let Some(dest) = file.path() {
                    match save_transformed_image(&img, transform, &dest, 92) {
                        Ok(()) => {
                            ui.shell.show_toast(
                                &format!("Kaydedildi: {}", dest.file_name().and_then(|s| s.to_str()).unwrap_or("")),
                                "ok",
                            );
                        }
                        Err(e) => ui.shell.show_toast(&format!("Kaydetme hatası: {e}"), "danger"),
                    }
                }
            }
        });
    }

    fn trigger_video_speed(&self, speed: f64) {
        let Some(item) = self.current_item() else { return };
        if !item.kind.is_video() {
            return;
        }
        self.update_speed_buttons(speed);
        let (gen, tx) = {
            let mut st = self.state.borrow_mut();
            st.video_speed = speed;
            (st.load_gen, st.tx.clone())
        };
        if (speed - 1.0).abs() < 0.01 {
            self.media_stream.pause();
            self.media_stream.set_filename(Some(&item.path));
            self.media_stream.play();
            self.btn_play.set_label("⏸");
            return;
        }
        self.shell
            .show_toast(&format!("{speed:.1}× hız önizlemesi hazırlanıyor…"), "info");
        let path_c = item.path.clone();
        thread::spawn(move || match transcode_video_preview(&path_c, speed) {
            Ok(out) => {
                let _ = tx.send(BgMsg::VideoPreviewReady {
                    gen,
                    preview_path: out,
                    speed,
                    was_fallback: false,
                });
            }
            Err(err) => {
                let _ = tx.send(BgMsg::VideoPreviewFailed { gen, err });
            }
        });
    }

    fn update_speed_buttons(&self, active_speed: f64) {
        for (sp, btn) in &self.speed_btns {
            if (*sp - active_speed).abs() < 0.05 {
                btn.add_css_class("boru-seg-btn-active");
            } else {
                btn.remove_css_class("boru-seg-btn-active");
            }
        }
    }

    fn step_video_frame(&self, dir: i64) {
        let fps = self
            .state
            .borrow()
            .current_meta
            .as_ref()
            .and_then(|m| m.fps)
            .filter(|f| *f > 1.0 && *f < 240.0)
            .unwrap_or(30.0);
        self.media_stream.pause();
        self.btn_play.set_label("▶");
        let step_us = (1_000_000.0 / fps).round() as i64;
        let cur = self.media_stream.timestamp();
        let dur = self.media_stream.duration();
        let next = (cur + dir * step_us).clamp(0, if dur > 0 { dur } else { i64::MAX });
        self.media_stream.seek(next);
    }

    fn clear_badges(&self) {
        while let Some(c) = self.badges_box.first_child() {
            self.badges_box.remove(&c);
        }
    }

    fn refresh_badges(&self, item: &MediaItem, meta: Option<&MediaMetadata>) {
        self.clear_badges();
        let fmt_b = make_badge(&item.ext_upper, "");
        self.badges_box.append(&fmt_b);
        if item.is_apple {
            self.badges_box.append(&make_badge("APPLE", "boru-badge-info"));
        }
        if item.is_raw {
            self.badges_box.append(&make_badge("RAW", "boru-badge-warn"));
        }
        if let Some(m) = meta {
            if let Some(hdr) = &m.hdr_format {
                if hdr != "SDR" {
                    self.badges_box.append(&make_badge(hdr, "boru-badge-ok"));
                }
            }
            if m.has_gps {
                self.badges_box.append(&make_badge("GPS", "boru-badge-warn"));
            }
            if let (Some(w), Some(h)) = (m.width, m.height) {
                self.badges_box.append(&make_badge(&format!("{w}×{h}"), ""));
            }
        }
    }

    fn render_inspector(&self, meta: Option<&MediaMetadata>) {
        while let Some(c) = self.info_content.first_child() {
            self.info_content.remove(&c);
        }
        let heading = Label::new(Some("BİLGİ & EXIF"));
        heading.add_css_class("boru-section-label");
        heading.set_xalign(0.0);
        self.info_content.append(&heading);

        let Some(m) = meta else {
            let empty = Label::new(Some("Medya seçildiğinde detaylar burada görünür."));
            empty.add_css_class("boru-caption");
            empty.set_wrap(true);
            empty.set_xalign(0.0);
            self.info_content.append(&empty);
            return;
        };

        let add_kv = |parent: &GtkBox, k: &str, v: &str| {
            let row = GtkBox::new(Orientation::Horizontal, 8);
            let kl = Label::new(Some(k));
            kl.add_css_class("boru-caption");
            kl.set_xalign(0.0);
            kl.set_width_chars(10);
            let vl = Label::new(Some(v));
            vl.add_css_class("boru-mono");
            vl.set_xalign(1.0);
            vl.set_hexpand(true);
            vl.set_ellipsize(EllipsizeMode::Middle);
            vl.set_selectable(true);
            row.append(&kl);
            row.append(&vl);
            parent.append(&row);
        };

        let gen_card = GtkBox::new(Orientation::Vertical, 6);
        gen_card.add_css_class("boru-card-tight");
        add_kv(&gen_card, "Format", &m.format_label);
        add_kv(&gen_card, "Boyut", &format_bytes(m.size_bytes));
        if let (Some(w), Some(h)) = (m.width, m.height) {
            add_kv(&gen_card, "Çözünürlük", &format!("{w} × {h}"));
        }
        if let Some(fc) = m.frame_count {
            if fc > 1 {
                add_kv(&gen_card, "Kare", &fc.to_string());
            }
        }
        add_kv(&gen_card, "Tarih", &m.modified_str);
        self.info_content.append(&gen_card);

        if m.make.is_some()
            || m.model.is_some()
            || m.iso.is_some()
            || m.aperture.is_some()
            || m.exposure.is_some()
            || m.has_gps
        {
            let ex_lbl = Label::new(Some("KAMERA & EXIF"));
            ex_lbl.add_css_class("boru-section-label");
            ex_lbl.set_xalign(0.0);
            ex_lbl.set_margin_top(6);
            self.info_content.append(&ex_lbl);

            let ex_card = GtkBox::new(Orientation::Vertical, 6);
            ex_card.add_css_class("boru-card-tight");
            if let Some(v) = &m.make { add_kv(&ex_card, "Üretici", v); }
            if let Some(v) = &m.model { add_kv(&ex_card, "Kamera", v); }
            if let Some(v) = &m.lens { add_kv(&ex_card, "Lens", v); }
            if let Some(v) = &m.aperture { add_kv(&ex_card, "Diyafram", v); }
            if let Some(v) = &m.exposure { add_kv(&ex_card, "Enstantane", v); }
            if let Some(v) = &m.iso { add_kv(&ex_card, "ISO", v); }
            if let Some(v) = &m.focal_length { add_kv(&ex_card, "Odak", v); }
            if let Some(v) = &m.date_taken { add_kv(&ex_card, "Çekim", v); }
            if let Some(v) = &m.gps_summary { add_kv(&ex_card, "GPS", v); }
            self.info_content.append(&ex_card);
        }

        if m.is_video || m.video_codec.is_some() || m.hdr_format.is_some() {
            let vd_lbl = Label::new(Some("VİDEO & RENK"));
            vd_lbl.add_css_class("boru-section-label");
            vd_lbl.set_xalign(0.0);
            vd_lbl.set_margin_top(6);
            self.info_content.append(&vd_lbl);

            let vd_card = GtkBox::new(Orientation::Vertical, 6);
            vd_card.add_css_class("boru-card-tight");
            if let Some(d) = m.duration_secs { add_kv(&vd_card, "Süre", &format_duration(d)); }
            if let Some(c) = &m.video_codec { add_kv(&vd_card, "Kodek", c); }
            if let Some(f) = m.fps { add_kv(&vd_card, "FPS", &format!("{f:.2}")); }
            if let Some(b) = m.bitrate_kbps { add_kv(&vd_card, "Bit hızı", &format!("{b} kb/sn")); }
            if let Some(pf) = &m.pixel_format { add_kv(&vd_card, "Piksel", pf); }
            if let Some(h) = &m.hdr_format { add_kv(&vd_card, "Dinamik", h); }
            if let Some(ac) = &m.audio_codec {
                let extra = m.audio_channels.map(|c| format!(" {c}ch")).unwrap_or_default();
                add_kv(&vd_card, "Ses", &format!("{ac}{extra}"));
            }
            self.info_content.append(&vd_card);
        }

        // Apple Live Photo quick export buttons
        if m.is_live_photo {
            let lv_lbl = Label::new(Some("LIVE PHOTO DIŞA AKTAR"));
            lv_lbl.add_css_class("boru-section-label");
            lv_lbl.set_xalign(0.0);
            lv_lbl.set_margin_top(6);
            self.info_content.append(&lv_lbl);

            let lv_row = GtkBox::new(Orientation::Horizontal, 6);
            for (lbl, tgt) in [
                ("MP4", ConvertTarget::Mp4H264),
                ("GIF", ConvertTarget::Gif),
                ("PNG", ConvertTarget::Png),
            ] {
                let b = Button::with_label(lbl);
                b.add_css_class("boru-btn");
                let ui = self.clone();
                let src = PathBuf::from(&m.path);
                let lv = m.live_video_path.as_ref().map(PathBuf::from);
                b.connect_clicked(move |_| {
                    ui.enqueue_convert_item(src.clone(), lv.clone());
                    ui.set_convert_target(tgt);
                    ui.open_converter_view();
                });
                lv_row.append(&b);
            }
            self.info_content.append(&lv_row);
        }

        // Quick actions
        let act_col = GtkBox::new(Orientation::Vertical, 6);
        act_col.set_margin_top(8);
        let btn_copy = Button::with_label("Yolu Kopyala");
        btn_copy.add_css_class("boru-btn");
        {
            let p_str = m.path.clone();
            let sh = self.shell.clone();
            btn_copy.connect_clicked(move |_| {
                if copy_text_to_clipboard(&p_str) {
                    sh.show_toast("Dosya yolu panoya kopyalandı.", "ok");
                } else {
                    sh.show_toast("wl-copy bulunamadı.", "warn");
                }
            });
        }
        let btn_show = Button::with_label("Klasörde Göster");
        btn_show.add_css_class("boru-btn");
        {
            let p = PathBuf::from(&m.path);
            btn_show.connect_clicked(move |_| {
                let dir = p.parent().unwrap_or_else(|| Path::new("/"));
                let _ = spawn_detached("boru-files", &[dir.display().to_string()], None);
            });
        }
        act_col.append(&btn_copy);
        act_col.append(&btn_show);
        self.info_content.append(&act_col);
    }

    fn rebuild_filmstrip(&self) {
        while let Some(c) = self.filmstrip_box.first_child() {
            self.filmstrip_box.remove(&c);
        }
        let (dir_gen, items, tx) = {
            let mut st = self.state.borrow_mut();
            st.thumb_widgets.clear();
            let list: Vec<(usize, MediaItem)> = st
                .filtered_indices
                .iter()
                .enumerate()
                .filter_map(|(pos, &idx)| st.all_items.get(idx).cloned().map(|it| (pos, it)))
                .collect();
            (st.dir_gen, list, st.tx.clone())
        };

        let cur_pos = self.state.borrow().current_filtered_pos;
        let mut jobs: Vec<MediaItem> = Vec::new();
        for (pos, item) in items {
            let btn = Button::new();
            btn.add_css_class("boru-kg-thumb");
            if Some(pos) == cur_pos {
                btn.add_css_class("boru-kg-thumb-active");
            }
            btn.set_tooltip_text(Some(&item.name));

            let inner = GtkBox::new(Orientation::Vertical, 2);
            inner.set_halign(Align::Center);
            inner.set_valign(Align::Center);
            let pic = Picture::new();
            pic.set_size_request(62, 42);
            pic.set_content_fit(ContentFit::Cover);
            pic.set_can_shrink(true);
            let tag = Label::new(Some(if item.is_live_photo() {
                "LIVE"
            } else {
                &item.ext_upper
            }));
            tag.add_css_class("boru-kg-format-tag");
            inner.append(&pic);
            inner.append(&tag);
            btn.set_child(Some(&inner));

            let ui = self.clone();
            btn.connect_clicked(move |_| {
                ui.state.borrow_mut().current_filtered_pos = Some(pos);
                ui.highlight_filmstrip_active();
                ui.load_current();
            });
            self.filmstrip_box.append(&btn);
            self.state.borrow_mut().thumb_widgets.insert(item.path.clone(), pic);
            jobs.push(item);
        }

        // Background thumbnail generator (caps batch work safely)
        if !jobs.is_empty() {
            thread::spawn(move || {
                for item in jobs.into_iter().take(120) {
                    if let Some(tp) = generate_thumbnail(&item) {
                        if tx
                            .send(BgMsg::ThumbReady {
                                dir_gen,
                                path: item.path,
                                thumb_path: tp,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            });
        }
    }

    fn highlight_filmstrip_active(&self) {
        let cur = self.state.borrow().current_filtered_pos;
        let mut child = self.filmstrip_box.first_child();
        let mut idx = 0usize;
        while let Some(w) = child {
            if Some(idx) == cur {
                w.add_css_class("boru-kg-thumb-active");
            } else {
                w.remove_css_class("boru-kg-thumb-active");
            }
            child = w.next_sibling();
            idx += 1;
        }
    }

    // ---- Converter helpers ----

    fn open_converter_view(&self) {
        self.state.borrow_mut().in_converter = true;
        self.update_nav_active();
        self.rebuild_convert_queue();
        self.rebuild_target_buttons();
    }

    fn enqueue_convert_item(&self, path: PathBuf, live_video: Option<PathBuf>) {
        let mut st = self.state.borrow_mut();
        if !st.conv_queue.iter().any(|q| q.path == path) {
            st.conv_queue.push(ConvertQueueItem {
                path,
                status: "Bekliyor".into(),
                status_cls: "",
                live_video,
            });
        }
        drop(st);
        self.rebuild_convert_queue();
        self.update_nav_active();
    }

    fn rebuild_convert_queue(&self) {
        while let Some(c) = self.conv_queue_list.first_child() {
            self.conv_queue_list.remove(&c);
        }
        let st = self.state.borrow();
        if st.conv_queue.is_empty() {
            let empty = Label::new(Some("Henüz dönüştürme kuyruğunda dosya yok.\nAktif medyayı veya klasör ekleyin."));
            empty.add_css_class("boru-caption");
            empty.set_margin_top(16);
            empty.set_margin_bottom(16);
            empty.set_justify(gtk4::Justification::Center);
            let row = ListBoxRow::new();
            row.set_selectable(false);
            row.set_child(Some(&empty));
            self.conv_queue_list.append(&row);
            return;
        }
        for item in &st.conv_queue {
            let row_box = GtkBox::new(Orientation::Horizontal, 8);
            row_box.set_margin_top(2);
            row_box.set_margin_bottom(2);
            let name = item.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let lbl = Label::new(Some(name));
            lbl.set_xalign(0.0);
            lbl.set_hexpand(true);
            lbl.set_ellipsize(EllipsizeMode::Middle);
            row_box.append(&lbl);
            if item.live_video.is_some() {
                row_box.append(&make_badge("LIVE", "boru-badge-warn"));
            }
            row_box.append(&make_badge(&item.status, item.status_cls));
            let row = ListBoxRow::new();
            row.set_selectable(false);
            row.set_child(Some(&row_box));
            self.conv_queue_list.append(&row);
        }
    }

    fn set_convert_category(&self, cat: ConvertCategory) {
        {
            let mut st = self.state.borrow_mut();
            st.conv_category = cat;
            let list = ConvertTarget::targets_for(cat);
            if !list.contains(&st.conv_target) {
                st.conv_target = list[0];
            }
        }
        for (btn, active) in [
            (&self.cat_photo_btn, cat == ConvertCategory::Photo),
            (&self.cat_video_btn, cat == ConvertCategory::Video),
            (&self.cat_audio_btn, cat == ConvertCategory::Audio),
        ] {
            if active {
                btn.add_css_class("boru-seg-btn-active");
            } else {
                btn.remove_css_class("boru-seg-btn-active");
            }
        }
        self.resize_section.set_visible(cat == ConvertCategory::Photo);
        self.hdr_row.set_visible(cat == ConvertCategory::Video);
        self.rebuild_target_buttons();
    }

    fn set_convert_target(&self, tgt: ConvertTarget) {
        let cat = tgt.category();
        self.state.borrow_mut().conv_target = tgt;
        self.set_convert_category(cat);
    }

    fn rebuild_target_buttons(&self) {
        while let Some(c) = self.target_box.first_child() {
            self.target_box.remove(&c);
        }
        let (cat, cur) = {
            let st = self.state.borrow();
            (st.conv_category, st.conv_target)
        };
        for &tgt in ConvertTarget::targets_for(cat) {
            let b = Button::with_label(tgt.label());
            b.add_css_class("boru-seg-btn");
            if tgt == cur {
                b.add_css_class("boru-seg-btn-active");
            }
            let ui = self.clone();
            b.connect_clicked(move |_| {
                ui.state.borrow_mut().conv_target = tgt;
                ui.rebuild_target_buttons();
            });
            self.target_box.append(&b);
        }
    }

    fn start_conversion(&self) {
        let (job_gen, paths, opts, tx) = {
            let mut st = self.state.borrow_mut();
            if st.conv_running {
                return;
            }
            if st.conv_queue.is_empty() {
                drop(st);
                self.shell.show_toast("Kuyruk boş — önce dosya ekleyin.", "warn");
                return;
            }
            st.conv_running = true;
            st.conv_job_gen = st.conv_job_gen.wrapping_add(1);
            for q in &mut st.conv_queue {
                q.status = "Sırada".into();
                q.status_cls = "";
            }
            let opts = ConvertOptions {
                target: st.conv_target,
                quality: st.conv_quality,
                max_width: st.conv_max_width,
                preserve_exif: st.conv_preserve_exif,
                strip_gps: st.conv_strip_gps,
                hdr_to_sdr: st.conv_hdr_to_sdr,
                output_dir: st.conv_output_dir.clone(),
            };
            let list: Vec<PathBuf> = if st.conv_batch_mode {
                st.conv_queue.iter().map(|q| q.path.clone()).collect()
            } else {
                vec![st.conv_queue[0].path.clone()]
            };
            (st.conv_job_gen, list, opts, st.tx.clone())
        };

        self.btn_conv_start.set_sensitive(false);
        self.conv_progress.set_fraction(0.0);
        self.lbl_conv_status
            .set_label(&format!("0 / {} dönüştürülüyor…", paths.len()));
        self.rebuild_convert_queue();

        thread::spawn(move || {
            let total = paths.len();
            let mut ok_count = 0usize;
            let mut err_count = 0usize;
            let mut last_dir: Option<PathBuf> = None;
            for (idx, p) in paths.into_iter().enumerate() {
                let res = convert_single(&p, &opts, None);
                if let Ok(ref cr) = res {
                    ok_count += 1;
                    last_dir = cr.output.parent().map(PathBuf::from);
                } else {
                    err_count += 1;
                }
                let _ = tx.send(BgMsg::ConvertItemDone {
                    job_gen,
                    idx,
                    total,
                    result: res,
                });
            }
            let _ = tx.send(BgMsg::ConvertFinished {
                job_gen,
                ok_count,
                err_count,
                last_dir,
            });
        });
    }

    fn toggle_fullscreen(&self) {
        let next = {
            let mut st = self.state.borrow_mut();
            st.fullscreen = !st.fullscreen;
            st.fullscreen
        };
        if next {
            self.shell.window.fullscreen();
            self.sidebar.set_visible(false);
            self.filmstrip_revealer.set_reveal_child(false);
            self.info_revealer.set_reveal_child(false);
        } else {
            self.shell.window.unfullscreen();
            self.sidebar.set_visible(true);
        }
    }

    fn handle_bg_msg(&self, msg: BgMsg) {
        match msg {
            BgMsg::DecodeReady { gen, item_path, result } => {
                let is_current = self.state.borrow().load_gen == gen;
                if !is_current {
                    return;
                }
                match result {
                    Ok(dec) => {
                        let has_anim = dec.frames.as_ref().map(|f| f.len() > 1).unwrap_or(false);
                        let is_raw = self.current_item().map(|i| i.is_raw).unwrap_or(false);
                        let label_txt = dec.source_label.clone();
                        {
                            let mut st = self.state.borrow_mut();
                            st.current_image = Some(dec.image);
                            st.current_is_preview = dec.is_preview;
                            st.current_decode_label = label_txt.clone();
                            st.anim_frames = dec.frames;
                        }
                        if is_raw {
                            self.btn_raw_mode.set_label(&label_txt);
                        }
                        self.stage_stack.set_visible_child_name("photo");
                        self.render_photo();
                        if has_anim {
                            self.anim_pill.set_visible(true);
                            self.anim_pill.set_label("⏸ GIF");
                            self.start_anim_timer();
                        }
                    }
                    Err(err) => {
                        let has_preview = self.state.borrow().current_image.is_some();
                        if has_preview {
                            self.shell
                                .show_toast(&format!("Tam çözümleme yedek modda: {err}"), "warn");
                        } else {
                            self.lbl_error_title.set_label(&format!(
                                "Açılamadı: {}",
                                item_path.file_name().and_then(|s| s.to_str()).unwrap_or("")
                            ));
                            self.lbl_error_detail.set_label(&err);
                            self.stage_stack.set_visible_child_name("error");
                        }
                    }
                }
            }
            BgMsg::MetadataReady { gen, meta } => {
                if self.state.borrow().load_gen != gen {
                    return;
                }
                if let Some(item) = self.current_item() {
                    self.refresh_badges(&item, Some(&meta));
                }
                self.render_inspector(Some(&meta));
                self.state.borrow_mut().current_meta = Some(*meta);
            }
            BgMsg::ThumbReady { dir_gen, path, thumb_path } => {
                if self.state.borrow().dir_gen != dir_gen {
                    return;
                }
                let pic_opt = self.state.borrow().thumb_widgets.get(&path).cloned();
                if let Some(pic) = pic_opt {
                    pic.set_filename(Some(&thumb_path));
                }
            }
            BgMsg::VideoPreviewReady { gen, preview_path, speed, was_fallback } => {
                if self.state.borrow().load_gen != gen {
                    return;
                }
                self.media_stream.pause();
                self.media_stream.set_filename(Some(&preview_path));
                self.media_stream.play();
                self.btn_play.set_label("⏸");
                if was_fallback {
                    self.shell
                        .show_toast("FFmpeg uyumlu önizleme ile oynatılıyor.", "info");
                } else {
                    self.shell.show_toast(&format!("{speed:.1}× hız hazır."), "ok");
                }
            }
            BgMsg::VideoPreviewFailed { gen, err } => {
                if self.state.borrow().load_gen != gen {
                    return;
                }
                self.lbl_error_title.set_label("Video çözülemedi");
                self.lbl_error_detail.set_label(&err);
                self.stage_stack.set_visible_child_name("error");
            }
            BgMsg::ConvertItemDone { job_gen, idx, total, result } => {
                if self.state.borrow().conv_job_gen != job_gen {
                    return;
                }
                let mut st = self.state.borrow_mut();
                if let Some(q) = st.conv_queue.get_mut(idx) {
                    match result {
                        Ok(ref cr) => {
                            let sz = format_bytes(cr.output_bytes);
                            q.status = format!("✓ {sz}");
                            q.status_cls = "boru-badge-ok";
                        }
                        Err(_) => {
                            q.status = "Hata".into();
                            q.status_cls = "boru-badge-danger";
                        }
                    }
                }
                drop(st);
                self.rebuild_convert_queue();
                let frac = ((idx + 1) as f64) / (total.max(1) as f64);
                self.conv_progress.set_fraction(frac);
                self.lbl_conv_status
                    .set_label(&format!("{} / {total} tamamlandı…", idx + 1));
            }
            BgMsg::ConvertFinished { job_gen, ok_count, err_count, last_dir } => {
                {
                    let mut st = self.state.borrow_mut();
                    if st.conv_job_gen != job_gen {
                        return;
                    }
                    st.conv_running = false;
                    if last_dir.is_some() {
                        st.conv_last_output_dir = last_dir;
                    }
                }
                self.btn_conv_start.set_sensitive(true);
                self.btn_conv_open_out
                    .set_sensitive(self.state.borrow().conv_last_output_dir.is_some());
                let msg = format!("{ok_count} dosya dönüştürüldü, {err_count} hata.");
                self.lbl_conv_status.set_label(&msg);
                self.shell
                    .show_toast(&msg, if err_count == 0 { "ok" } else { "warn" });
            }
        }
    }
}

fn make_badge(text: &str, extra_cls: &str) -> Label {
    let lbl = Label::new(Some(text));
    lbl.add_css_class("boru-badge");
    if !extra_cls.is_empty() {
        lbl.add_css_class(extra_cls);
    }
    lbl
}

fn make_nav_item(title: &str) -> (Button, Label) {
    let btn = Button::new();
    btn.add_css_class("boru-nav-item");
    let row = GtkBox::new(Orientation::Horizontal, 8);
    let lbl = Label::new(Some(title));
    lbl.set_xalign(0.0);
    lbl.set_hexpand(true);
    let cnt = Label::new(Some("0"));
    cnt.add_css_class("boru-badge");
    row.append(&lbl);
    row.append(&cnt);
    btn.set_child(Some(&row));
    (btn, cnt)
}

pub fn build_and_present(app: &Application, initial_path: Option<PathBuf>) {
    let shell = BoruWindowShell::new(app, "Görü", "", 1280, 820, true);
    let (tx, rx) = mpsc::channel::<BgMsg>();
    let caps = codec_capabilities();

    let state = Rc::new(RefCell::new(AppState {
        folder: home_dir().join("Pictures"),
        all_items: Vec::new(),
        filtered_indices: Vec::new(),
        current_filtered_pos: None,
        active_filter: SidebarFilter::All,
        in_converter: false,
        load_gen: 0,
        dir_gen: 0,
        current_image: None,
        current_is_preview: false,
        current_decode_label: String::new(),
        current_meta: None,
        transform: ImageTransform::default(),
        fit_mode: true,
        zoom_pct: 100.0,
        anim_frames: None,
        anim_idx: 0,
        anim_playing: true,
        anim_gen: 0,
        live_active: false,
        video_speed: 1.0,
        video_fallback_attempted: false,
        video_loop: false,
        video_muted: false,
        video_volume: 0.9,
        seek_guard: false,
        fullscreen: false,
        thumb_widgets: HashMap::new(),
        conv_batch_mode: false,
        conv_queue: Vec::new(),
        conv_category: ConvertCategory::Photo,
        conv_target: ConvertTarget::Png,
        conv_quality: 90,
        conv_max_width: None,
        conv_preserve_exif: true,
        conv_strip_gps: false,
        conv_hdr_to_sdr: false,
        conv_output_dir: None,
        conv_last_output_dir: None,
        conv_running: false,
        conv_job_gen: 0,
        tx,
    }));

    // Outer horizontal layout: translucent sidebar (left) + floating 20px sheet (right)
    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // ---- Sidebar ----
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(192, -1);
    sidebar.set_hexpand(false);

    let lib_lbl = Label::new(Some("GALERİ"));
    lib_lbl.add_css_class("boru-section-label");
    lib_lbl.set_xalign(0.0);
    sidebar.append(&lib_lbl);

    let (nav_all, cnt_all) = make_nav_item("Tümü");
    let (nav_photos, cnt_photos) = make_nav_item("Fotoğraflar");
    let (nav_videos, cnt_videos) = make_nav_item("Videolar");
    let (nav_apple, cnt_apple) = make_nav_item("Apple & RAW");
    let (nav_conv, cnt_conv) = make_nav_item("Dönüştürücü");
    for b in [&nav_all, &nav_photos, &nav_videos, &nav_apple, &nav_conv] {
        sidebar.append(b);
    }

    let albums_head = GtkBox::new(Orientation::Horizontal, 6);
    let title = Label::new(Some("ALBÜMLER"));
    title.add_css_class("boru-section-label");
    title.set_hexpand(true);
    title.set_xalign(0.0);
    let refresh = Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("Albümleri tara"));
    albums_head.append(&title);
    albums_head.append(&refresh);
    sidebar.append(&albums_head);
    let album_list = GtkBox::new(Orientation::Vertical, 3);
    let scroll = ScrolledWindow::new();
    scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&album_list));
    sidebar.append(&scroll);

    let btn_open_file = Button::with_label("Dosya aç…");
    btn_open_file.add_css_class("boru-btn-primary");
    btn_open_file.set_margin_top(8);
    btn_open_file.set_margin_end(12);
    sidebar.append(&btn_open_file);

    let codec_lbl = Label::new(Some("KODEK DURUMU"));
    codec_lbl.add_css_class("boru-section-label");
    codec_lbl.set_xalign(0.0);
    let codecs = GtkBox::new(Orientation::Vertical, 6);
    codecs.append(&codec_lbl);

    let codec_grid = gtk4::FlowBox::new();
    codec_grid.set_selection_mode(SelectionMode::None);
    codec_grid.set_max_children_per_line(3);
    codec_grid.set_row_spacing(4);
    codec_grid.set_column_spacing(4);
    codec_grid.set_margin_end(12);
    for (name, ok) in [
        ("HEIF", caps.has_heif_dec),
        ("AVIF", caps.has_avif_dec),
        ("JXL", caps.has_jxl_dec),
        ("RAW", caps.has_raw_dec),
        ("FFmpeg", caps.has_ffmpeg),
        ("mpv", caps.has_mpv),
    ] {
        let b = make_badge(name, if ok { "boru-badge-ok" } else { "boru-badge-warn" });
        codec_grid.insert(&b, -1);
    }
    codecs.append(&codec_grid);
    root.append(&sidebar);

    // ---- Floating 20px Sheet ----
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    let main_stack = Stack::new();
    main_stack.set_transition_type(StackTransitionType::Crossfade);
    main_stack.set_transition_duration(140);
    main_stack.set_hexpand(true);
    main_stack.set_vexpand(true);

    // ==== Viewer Page ====
    let viewer_page = GtkBox::new(Orientation::Vertical, 0);
    viewer_page.set_hexpand(true);
    viewer_page.set_vexpand(true);

    let topbar = GtkBox::new(Orientation::Horizontal, 8);
    topbar.add_css_class("boru-kg-topbar");

    let btn_prev = Button::with_label("◀");
    btn_prev.add_css_class("boru-btn");
    btn_prev.set_tooltip_text(Some("Önceki (←)"));
    let btn_next = Button::with_label("▶");
    btn_next.add_css_class("boru-btn");
    btn_next.set_tooltip_text(Some("Sonraki (→)"));
    let lbl_index = Label::new(Some("0 / 0"));
    lbl_index.add_css_class("boru-mono");
    lbl_index.add_css_class("boru-muted");

    let lbl_filename = Label::new(Some("Görü"));
    lbl_filename.add_css_class("boru-heading");
    lbl_filename.set_ellipsize(EllipsizeMode::Middle);
    lbl_filename.set_hexpand(true);
    lbl_filename.set_xalign(0.0);

    let badges_box = GtkBox::new(Orientation::Horizontal, 4);
    badges_box.set_valign(Align::Center);

    let btn_live = Button::with_label("● LIVE");
    btn_live.add_css_class("boru-kg-live-pill");
    btn_live.set_tooltip_text(Some("Apple Live Photo oynat/durdur (L)"));
    btn_live.set_visible(false);

    let btn_raw_mode = Button::with_label("RAW");
    btn_raw_mode.add_css_class("boru-btn");
    btn_raw_mode.set_visible(false);

    let btn_to_conv = Button::with_label("Dönüştür");
    btn_to_conv.add_css_class("boru-btn");
    let btn_drop = Button::with_label("BörüDrop");
    btn_drop.add_css_class("boru-btn");
    let btn_mpv = Button::with_label("mpv");
    btn_mpv.add_css_class("boru-btn");
    let btn_filmstrip_toggle = Button::with_label("Şerit");
    btn_filmstrip_toggle.add_css_class("boru-btn");
    let btn_info_toggle = Button::with_label("Bilgi");
    btn_info_toggle.add_css_class("boru-btn");
    let btn_fullscreen = Button::with_label("Tam Ekran");
    btn_fullscreen.add_css_class("boru-btn");

    for w in [
        btn_prev.upcast_ref::<gtk4::Widget>(),
        btn_next.upcast_ref(),
        lbl_index.upcast_ref(),
        lbl_filename.upcast_ref(),
        badges_box.upcast_ref(),
        btn_live.upcast_ref(),
        btn_raw_mode.upcast_ref(),
        btn_info_toggle.upcast_ref(),
        btn_fullscreen.upcast_ref(),
    ] {
        topbar.append(w);
    }
    let menu = gtk4::MenuButton::new();
    menu.set_icon_name("view-more-symbolic");
    let actions = GtkBox::new(Orientation::Vertical, 4);
    let copy = Button::with_label("Albüme kopyala…");
    let move_file = Button::with_label("Albüme taşı…");
    for b in [&copy,&move_file,&btn_to_conv,&btn_drop,&btn_mpv,&btn_filmstrip_toggle] {
        actions.append(b);
    }
    actions.append(&codecs);
    let pop = gtk4::Popover::new();
    pop.set_child(Some(&actions));
    menu.set_popover(Some(&pop));
    topbar.append(&menu);
    viewer_page.append(&topbar);

    // Secondary compact photo tools bar (transforms + 12px knobless zoom slider)
    let photo_tools_box = GtkBox::new(Orientation::Horizontal, 8);
    photo_tools_box.set_margin_start(16);
    photo_tools_box.set_margin_end(16);
    photo_tools_box.set_margin_bottom(4);

    let btn_rot_ccw = Button::with_label("↺");
    btn_rot_ccw.set_tooltip_text(Some("Sola döndür (Shift+R)"));
    let btn_rot_cw = Button::with_label("↻");
    btn_rot_cw.set_tooltip_text(Some("Sağa döndür (R)"));
    let btn_flip_h = Button::with_label("⇆");
    btn_flip_h.set_tooltip_text(Some("Yatay çevir (H)"));
    let btn_flip_v = Button::with_label("⇅");
    btn_flip_v.set_tooltip_text(Some("Dikey çevir (V)"));

    let dirty_tools_box = GtkBox::new(Orientation::Horizontal, 6);
    dirty_tools_box.set_visible(false);
    let btn_save = Button::with_label("Kaydet");
    btn_save.add_css_class("boru-btn-primary");
    let btn_save_as = Button::with_label("Farklı Kaydet");
    let btn_reset_tf = Button::with_label("Sıfırla");
    dirty_tools_box.append(&btn_save);
    dirty_tools_box.append(&btn_save_as);
    dirty_tools_box.append(&btn_reset_tf);

    let pt_spacer = GtkBox::new(Orientation::Horizontal, 0);
    pt_spacer.set_hexpand(true);

    let zoom_seg = GtkBox::new(Orientation::Horizontal, 2);
    zoom_seg.add_css_class("boru-segmented");
    let btn_fit = Button::with_label("Sığdır");
    btn_fit.add_css_class("boru-seg-btn");
    btn_fit.add_css_class("boru-seg-btn-active");
    let btn_100 = Button::with_label("1:1");
    btn_100.add_css_class("boru-seg-btn");
    zoom_seg.append(&btn_fit);
    zoom_seg.append(&btn_100);

    let zoom_adj = Adjustment::new(100.0, 10.0, 400.0, 5.0, 25.0, 0.0);
    let zoom_scale = Scale::new(Orientation::Horizontal, Some(&zoom_adj));
    zoom_scale.set_draw_value(false);
    zoom_scale.set_size_request(140, 12);
    zoom_scale.set_valign(Align::Center);
    zoom_scale.set_tooltip_text(Some("Yakınlaştırma (%)"));
    let lbl_zoom = Label::new(Some("100%"));
    lbl_zoom.add_css_class("boru-mono");
    lbl_zoom.set_width_chars(5);
    lbl_zoom.set_xalign(1.0);

    for w in [
        btn_rot_ccw.upcast_ref::<gtk4::Widget>(),
        btn_rot_cw.upcast_ref(),
        btn_flip_h.upcast_ref(),
        btn_flip_v.upcast_ref(),
        dirty_tools_box.upcast_ref(),
        pt_spacer.upcast_ref(),
        zoom_seg.upcast_ref(),
        zoom_scale.upcast_ref(),
        lbl_zoom.upcast_ref(),
    ] {
        photo_tools_box.append(w);
    }
    viewer_page.append(&photo_tools_box);

    // Center row: Stage + collapsible right Info/EXIF drawer
    let center_row = GtkBox::new(Orientation::Horizontal, 0);
    center_row.set_hexpand(true);
    center_row.set_vexpand(true);

    let stage_card = GtkBox::new(Orientation::Vertical, 0);
    stage_card.add_css_class("boru-kg-stage");
    stage_card.set_hexpand(true);
    stage_card.set_vexpand(true);

    let stage_stack = Stack::new();
    stage_stack.set_transition_type(StackTransitionType::Crossfade);
    stage_stack.set_transition_duration(120);
    stage_stack.set_hexpand(true);
    stage_stack.set_vexpand(true);

    // Photo sub-page (with Live Photo overlay + animated GIF pill)
    let photo_overlay = Overlay::new();
    let photo_scroll = ScrolledWindow::new();
    photo_scroll.set_policy(PolicyType::Automatic, PolicyType::Automatic);
    photo_scroll.set_hexpand(true);
    photo_scroll.set_vexpand(true);
    let photo_picture = Picture::new();
    photo_picture.set_content_fit(ContentFit::Contain);
    photo_picture.set_can_shrink(true);
    photo_scroll.set_child(Some(&photo_picture));
    photo_overlay.set_child(Some(&photo_scroll));

    let live_stream = MediaFile::new();
    let live_picture = Picture::new();
    live_picture.set_content_fit(ContentFit::Contain);
    live_picture.set_can_shrink(true);
    live_picture.set_paintable(Some(&live_stream));
    live_picture.set_visible(false);
    photo_overlay.add_overlay(&live_picture);

    let anim_pill = Button::with_label("⏸ GIF");
    anim_pill.add_css_class("boru-btn");
    anim_pill.set_halign(Align::End);
    anim_pill.set_valign(Align::End);
    anim_pill.set_margin_end(14);
    anim_pill.set_margin_bottom(14);
    anim_pill.set_visible(false);
    photo_overlay.add_overlay(&anim_pill);
    stage_stack.add_named(&photo_overlay, Some("photo"));

    // Video sub-page (MediaFile + custom v2.0 matte OSD with 12px knobless sliders)
    let video_overlay = Overlay::new();
    let media_stream = MediaFile::new();
    let video_picture = Picture::new();
    video_picture.set_content_fit(ContentFit::Contain);
    video_picture.set_can_shrink(true);
    video_picture.set_hexpand(true);
    video_picture.set_vexpand(true);
    video_picture.set_paintable(Some(&media_stream));
    video_overlay.set_child(Some(&video_picture));

    let video_osd = GtkBox::new(Orientation::Vertical, 8);
    video_osd.add_css_class("boru-kg-video-osd");
    video_osd.set_valign(Align::End);
    video_osd.set_hexpand(true);

    let seek_adj = Adjustment::new(0.0, 0.0, 1.0, 0.1, 5.0, 0.0);
    let seek_scale = Scale::new(Orientation::Horizontal, Some(&seek_adj));
    seek_scale.set_draw_value(false);
    seek_scale.set_hexpand(true);
    seek_scale.set_size_request(-1, 12);
    video_osd.append(&seek_scale);

    let osd_row = GtkBox::new(Orientation::Horizontal, 8);
    let btn_step_back = Button::with_label("⏮ -1k");
    btn_step_back.set_tooltip_text(Some("1 kare geri (,)"));
    let btn_back5 = Button::with_label("-5s");
    let btn_play = Button::with_label("⏸");
    btn_play.add_css_class("boru-btn-primary");
    let btn_fwd5 = Button::with_label("+5s");
    let btn_step_fwd = Button::with_label("+1k ⏭");
    btn_step_fwd.set_tooltip_text(Some("1 kare ileri (.)"));

    let lbl_time = Label::new(Some("0:00 / 0:00"));
    lbl_time.add_css_class("boru-mono");
    lbl_time.add_css_class("boru-muted");

    let osd_spacer = GtkBox::new(Orientation::Horizontal, 0);
    osd_spacer.set_hexpand(true);

    let speed_seg = GtkBox::new(Orientation::Horizontal, 2);
    speed_seg.add_css_class("boru-segmented");
    let mut speed_btns = Vec::new();
    for (sp, lbl) in [(0.5_f64, "0.5×"), (1.0_f64, "1×"), (1.5_f64, "1.5×"), (2.0_f64, "2×")] {
        let b = Button::with_label(lbl);
        b.add_css_class("boru-seg-btn");
        if (sp - 1.0).abs() < 0.01 {
            b.add_css_class("boru-seg-btn-active");
        }
        speed_seg.append(&b);
        speed_btns.push((sp, b));
    }

    let btn_loop = Button::with_label("Döngü");
    btn_loop.add_css_class("boru-btn");
    let btn_mute = Button::with_label("🔊");
    btn_mute.add_css_class("boru-btn");
    let vol_adj = Adjustment::new(90.0, 0.0, 100.0, 2.0, 10.0, 0.0);
    let vol_scale = Scale::new(Orientation::Horizontal, Some(&vol_adj));
    vol_scale.set_draw_value(false);
    vol_scale.set_size_request(90, 12);
    vol_scale.set_valign(Align::Center);
    vol_scale.set_tooltip_text(Some("Ses seviyesi"));

    for w in [
        btn_step_back.upcast_ref::<gtk4::Widget>(),
        btn_back5.upcast_ref(),
        btn_play.upcast_ref(),
        btn_fwd5.upcast_ref(),
        btn_step_fwd.upcast_ref(),
        lbl_time.upcast_ref(),
        osd_spacer.upcast_ref(),
        speed_seg.upcast_ref(),
        btn_loop.upcast_ref(),
        btn_mute.upcast_ref(),
        vol_scale.upcast_ref(),
    ] {
        osd_row.append(w);
    }
    video_osd.append(&osd_row);
    video_overlay.add_overlay(&video_osd);
    stage_stack.add_named(&video_overlay, Some("video"));

    // Empty state
    let empty_box = GtkBox::new(Orientation::Vertical, 10);
    empty_box.add_css_class("boru-empty-state");
    empty_box.set_halign(Align::Center);
    empty_box.set_valign(Align::Center);
    let empty_title = Label::new(Some("Görü hazır"));
    empty_title.add_css_class("boru-display");
    let empty_sub = Label::new(Some(
        "Bir fotoğraf, Apple HEIC / ProRAW / Live Photo veya video sürükleyip bırakın.",
    ));
    empty_sub.add_css_class("boru-muted");
    let empty_btn = Button::with_label("Dosya / Klasör Aç…");
    empty_btn.add_css_class("boru-btn-primary");
    empty_box.append(&empty_title);
    empty_box.append(&empty_sub);
    empty_box.append(&empty_btn);
    stage_stack.add_named(&empty_box, Some("empty"));

    // Error state
    let err_box = GtkBox::new(Orientation::Vertical, 10);
    err_box.add_css_class("boru-error-state");
    err_box.set_halign(Align::Center);
    err_box.set_valign(Align::Center);
    let lbl_error_title = Label::new(Some("Medya açılamadı"));
    lbl_error_title.add_css_class("boru-heading");
    lbl_error_title.add_css_class("boru-danger-text");
    let lbl_error_detail = Label::new(Some(""));
    lbl_error_detail.add_css_class("boru-muted");
    lbl_error_detail.set_wrap(true);
    let err_mpv = Button::with_label("mpv ile Aç");
    err_mpv.add_css_class("boru-btn-primary");
    err_box.append(&lbl_error_title);
    err_box.append(&lbl_error_detail);
    err_box.append(&err_mpv);
    stage_stack.add_named(&err_box, Some("error"));

    stage_card.append(&stage_stack);
    center_row.append(&stage_card);

    // Collapsible right EXIF/Info drawer
    let info_revealer = Revealer::new();
    info_revealer.set_transition_type(RevealerTransitionType::SlideLeft);
    info_revealer.set_transition_duration(180);
    info_revealer.set_reveal_child(false);
    let info_scroll = ScrolledWindow::new();
    info_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    info_scroll.set_size_request(290, -1);
    info_scroll.add_css_class("boru-kg-inspector");
    let info_content = GtkBox::new(Orientation::Vertical, 8);
    info_scroll.set_child(Some(&info_content));
    info_revealer.set_child(Some(&info_scroll));
    center_row.append(&info_revealer);

    viewer_page.append(&center_row);

    // Collapsible bottom filmstrip
    let filmstrip_revealer = Revealer::new();
    filmstrip_revealer.set_transition_type(RevealerTransitionType::SlideUp);
    filmstrip_revealer.set_transition_duration(180);
    filmstrip_revealer.set_reveal_child(true);
    let filmstrip_scroll = ScrolledWindow::new();
    filmstrip_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
    filmstrip_scroll.add_css_class("boru-kg-filmstrip");
    let filmstrip_box = GtkBox::new(Orientation::Horizontal, 8);
    filmstrip_scroll.set_child(Some(&filmstrip_box));
    filmstrip_revealer.set_child(Some(&filmstrip_scroll));
    viewer_page.append(&filmstrip_revealer);

    let gallery = GtkBox::new(Orientation::Vertical, 10);
    gallery.set_margin_start(18);
    gallery.set_margin_end(18);
    gallery.set_margin_top(18);
    let album_title = Label::new(None);
    album_title.add_css_class("boru-heading");
    album_title.set_xalign(0.0);
    gallery.append(&album_title);
    let gallery_grid = gtk4::FlowBox::new();
    gallery_grid.add_css_class("goru-grid");
    gallery_grid.set_homogeneous(true);
    gallery_grid.set_selection_mode(SelectionMode::None);
    gallery_grid.set_valign(Align::Start);
    gallery_grid.set_row_spacing(6);
    gallery_grid.set_column_spacing(6);
    let gallery_scroll = ScrolledWindow::new();
    gallery_scroll.set_vexpand(true);
    gallery_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    let page = GtkBox::new(Orientation::Vertical, 10);
    page.append(&gallery_grid);
    let more = Button::with_label("Daha fazla göster");
    page.append(&more);
    gallery_scroll.set_child(Some(&page));
    gallery.append(&gallery_scroll);
    main_stack.add_named(&gallery,Some("gallery"));
    main_stack.add_named(&viewer_page, Some("viewer"));

    // ==== Converter Page ====
    let conv_page = GtkBox::new(Orientation::Vertical, 14);
    conv_page.set_margin_start(18);
    conv_page.set_margin_end(18);
    conv_page.set_margin_top(16);
    conv_page.set_margin_bottom(16);

    let conv_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let conv_title = Label::new(Some("Evrensel Medya & Apple Format Dönüştürücü"));
    conv_title.add_css_class("boru-display");
    conv_title.set_xalign(0.0);
    conv_title.set_hexpand(true);
    let mode_seg = GtkBox::new(Orientation::Horizontal, 2);
    mode_seg.add_css_class("boru-segmented");
    let seg_single = Button::with_label("Tek Dosya");
    seg_single.add_css_class("boru-seg-btn");
    seg_single.add_css_class("boru-seg-btn-active");
    let seg_batch = Button::with_label("Toplu İşlem");
    seg_batch.add_css_class("boru-seg-btn");
    mode_seg.append(&seg_single);
    mode_seg.append(&seg_batch);
    conv_hdr.append(&conv_title);
    conv_hdr.append(&mode_seg);
    conv_page.append(&conv_hdr);

    let conv_cols = GtkBox::new(Orientation::Horizontal, 16);
    conv_cols.set_hexpand(true);
    conv_cols.set_vexpand(true);

    // Left: Queue card
    let queue_card = GtkBox::new(Orientation::Vertical, 10);
    queue_card.add_css_class("boru-card");
    queue_card.set_hexpand(true);
    queue_card.set_vexpand(true);
    let q_btns = GtkBox::new(Orientation::Horizontal, 6);
    let btn_add_cur = Button::with_label("Aktif Medya");
    let btn_add_files = Button::with_label("Dosya Ekle…");
    let btn_add_folder = Button::with_label("Klasör Ekle…");
    let btn_clear_q = Button::with_label("Temizle");
    btn_clear_q.add_css_class("boru-btn-danger");
    for b in [&btn_add_cur, &btn_add_files, &btn_add_folder, &btn_clear_q] {
        q_btns.append(b);
    }
    queue_card.append(&q_btns);
    let q_scroll = ScrolledWindow::new();
    q_scroll.set_vexpand(true);
    let conv_queue_list = ListBox::new();
    conv_queue_list.set_selection_mode(SelectionMode::None);
    q_scroll.set_child(Some(&conv_queue_list));
    queue_card.append(&q_scroll);
    conv_cols.append(&queue_card);

    // Right: Settings card
    let opts_card = GtkBox::new(Orientation::Vertical, 12);
    opts_card.add_css_class("boru-card");
    opts_card.set_size_request(390, -1);

    let cat_lbl = Label::new(Some("KATEGORİ"));
    cat_lbl.add_css_class("boru-section-label");
    cat_lbl.set_xalign(0.0);
    opts_card.append(&cat_lbl);

    let cat_seg = GtkBox::new(Orientation::Horizontal, 2);
    cat_seg.add_css_class("boru-segmented");
    let cat_photo_btn = Button::with_label("Fotoğraf");
    cat_photo_btn.add_css_class("boru-seg-btn");
    cat_photo_btn.add_css_class("boru-seg-btn-active");
    let cat_video_btn = Button::with_label("Video");
    cat_video_btn.add_css_class("boru-seg-btn");
    let cat_audio_btn = Button::with_label("Ses Çıkar");
    cat_audio_btn.add_css_class("boru-seg-btn");
    for b in [&cat_photo_btn, &cat_video_btn, &cat_audio_btn] {
        b.set_hexpand(true);
        cat_seg.append(b);
    }
    opts_card.append(&cat_seg);

    let tgt_lbl = Label::new(Some("HEDEF FORMAT"));
    tgt_lbl.add_css_class("boru-section-label");
    tgt_lbl.set_xalign(0.0);
    opts_card.append(&tgt_lbl);

    let target_box = GtkBox::new(Orientation::Horizontal, 4);
    target_box.add_css_class("boru-segmented");
    target_box.set_homogeneous(false);
    let target_scroll = ScrolledWindow::new();
    target_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
    target_scroll.set_child(Some(&target_box));
    opts_card.append(&target_scroll);

    let q_hdr = GtkBox::new(Orientation::Horizontal, 8);
    let q_title = Label::new(Some("KALİTE"));
    q_title.add_css_class("boru-section-label");
    q_title.set_xalign(0.0);
    q_title.set_hexpand(true);
    let conv_quality_lbl = Label::new(Some("90%"));
    conv_quality_lbl.add_css_class("boru-mono");
    q_hdr.append(&q_title);
    q_hdr.append(&conv_quality_lbl);
    opts_card.append(&q_hdr);

    let conv_q_adj = Adjustment::new(90.0, 1.0, 100.0, 1.0, 10.0, 0.0);
    let conv_quality_scale = Scale::new(Orientation::Horizontal, Some(&conv_q_adj));
    conv_quality_scale.set_draw_value(false);
    conv_quality_scale.set_size_request(-1, 12);
    opts_card.append(&conv_quality_scale);

    // Resize selector (photos only)
    let resize_section = GtkBox::new(Orientation::Vertical, 6);
    let rsz_lbl = Label::new(Some("BOYUT SINIRI"));
    rsz_lbl.add_css_class("boru-section-label");
    rsz_lbl.set_xalign(0.0);
    let resize_box = GtkBox::new(Orientation::Horizontal, 2);
    resize_box.add_css_class("boru-segmented");
    resize_section.append(&rsz_lbl);
    resize_section.append(&resize_box);
    opts_card.append(&resize_section);

    // Matte capsule switches
    let make_switch_row = |title: &str, active: bool| -> (GtkBox, Switch) {
        let row = GtkBox::new(Orientation::Horizontal, 8);
        let l = Label::new(Some(title));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        let sw = Switch::new();
        sw.set_active(active);
        sw.set_valign(Align::Center);
        row.append(&l);
        row.append(&sw);
        (row, sw)
    };
    let (exif_row, sw_exif) = make_switch_row("EXIF ve meta verileri koru", true);
    let (gps_row, sw_strip_gps) = make_switch_row("GPS konum bilgisini temizle", false);
    let (hdr_row, sw_hdr_sdr) = make_switch_row("HDR → SDR ton eşleme", false);
    hdr_row.set_visible(false);
    opts_card.append(&exif_row);
    opts_card.append(&gps_row);
    opts_card.append(&hdr_row);

    // Output directory
    let out_row = GtkBox::new(Orientation::Horizontal, 8);
    let lbl_conv_out_dir = Label::new(Some("Kaynak dosyanın yanına (çakışmasız)"));
    lbl_conv_out_dir.add_css_class("boru-caption");
    lbl_conv_out_dir.set_hexpand(true);
    lbl_conv_out_dir.set_xalign(0.0);
    lbl_conv_out_dir.set_ellipsize(EllipsizeMode::Middle);
    let btn_pick_out = Button::with_label("Klasör…");
    let btn_reset_out = Button::with_label("Yanına");
    out_row.append(&lbl_conv_out_dir);
    out_row.append(&btn_pick_out);
    out_row.append(&btn_reset_out);
    opts_card.append(&out_row);

    let conv_spacer = GtkBox::new(Orientation::Vertical, 0);
    conv_spacer.set_vexpand(true);
    opts_card.append(&conv_spacer);

    let conv_progress = ProgressBar::new();
    conv_progress.add_css_class("boru-kg-progress");
    let lbl_conv_status = Label::new(Some("Hazır"));
    lbl_conv_status.add_css_class("boru-caption");
    lbl_conv_status.set_xalign(0.0);
    let conv_act_row = GtkBox::new(Orientation::Horizontal, 8);
    let btn_conv_start = Button::with_label("Dönüştürmeyi Başlat");
    btn_conv_start.add_css_class("boru-btn-primary");
    btn_conv_start.set_hexpand(true);
    let btn_conv_open_out = Button::with_label("Çıktı Klasörü");
    btn_conv_open_out.set_sensitive(false);
    conv_act_row.append(&btn_conv_start);
    conv_act_row.append(&btn_conv_open_out);

    opts_card.append(&conv_progress);
    opts_card.append(&lbl_conv_status);
    opts_card.append(&conv_act_row);
    conv_cols.append(&opts_card);
    conv_page.append(&conv_cols);
    main_stack.add_named(&conv_page, Some("converter"));

    sheet.append(&main_stack);
    root.append(&sheet);
    shell.set_body(&root);

    let ui = UiRefs {
        shell: shell.clone(),
        state,
        sidebar,
        main_stack,
        albums: Default::default(),
        album_gen: Default::default(),
        album_list, gallery_grid, album_title, more, gallery_scroll,
        gallery_items: Default::default(),
        nav_all,
        nav_photos,
        nav_videos,
        nav_apple,
        nav_conv,
        cnt_all,
        cnt_photos,
        cnt_videos,
        cnt_apple,
        cnt_conv,
        lbl_index,
        lbl_filename,
        badges_box,
        photo_tools_box,
        dirty_tools_box,
        btn_fit,
        btn_100,
        zoom_scale,
        lbl_zoom,
        btn_live,
        btn_raw_mode,
        btn_filmstrip_toggle,
        btn_info_toggle,
        btn_fullscreen,
        btn_mpv,
        btn_drop,
        stage_stack,
        photo_scroll,
        photo_picture,
        anim_pill,
        live_picture,
        video_picture,
        video_osd,
        media_stream,
        live_stream,
        btn_play,
        seek_scale,
        lbl_time,
        btn_loop,
        speed_btns,
        btn_mute,
        vol_scale,
        lbl_error_title,
        lbl_error_detail,
        info_revealer,
        info_content,
        filmstrip_revealer,
        filmstrip_box,
        seg_single,
        seg_batch,
        conv_queue_list,
        cat_photo_btn,
        cat_video_btn,
        cat_audio_btn,
        target_box,
        conv_quality_scale,
        conv_quality_lbl,
        resize_box,
        sw_exif,
        sw_strip_gps,
        sw_hdr_sdr,
        hdr_row,
        resize_section,
        lbl_conv_out_dir,
        btn_conv_start,
        btn_conv_open_out,
        conv_progress,
        lbl_conv_status,
        zoom_guard: Rc::new(Cell::new(false)),
    };

    // Populate resize capsules
    let resize_choices: [(Option<u32>, &str); 4] = [
        (None, "Orijinal"),
        (Some(3840), "4K"),
        (Some(1920), "1080p"),
        (Some(1280), "1280px"),
    ];
    let resize_btns: Rc<Vec<(Option<u32>, Button)>> = Rc::new(
        resize_choices
            .iter()
            .map(|&(mw, lbl)| {
                let b = Button::with_label(lbl);
                b.add_css_class("boru-seg-btn");
                if mw.is_none() {
                    b.add_css_class("boru-seg-btn-active");
                }
                b.set_hexpand(true);
                ui.resize_box.append(&b);
                (mw, b)
            })
            .collect(),
    );
    for (mw, b) in resize_btns.iter() {
        let ui_c = ui.clone();
        let all_b = resize_btns.clone();
        let mw_v = *mw;
        b.connect_clicked(move |_| {
            ui_c.state.borrow_mut().conv_max_width = mw_v;
            for (v, btn) in all_b.iter() {
                if *v == mw_v {
                    btn.add_css_class("boru-seg-btn-active");
                } else {
                    btn.remove_css_class("boru-seg-btn-active");
                }
            }
        });
    }

    // ---- Signal Wiring ----
    {
        let u = ui.clone();
        ui.nav_all.connect_clicked(move |_| u.browse(None, SidebarFilter::All));
    }
    {
        let u = ui.clone();
        ui.nav_photos.connect_clicked(move |_| u.browse(None, SidebarFilter::Photos));
    }
    {
        let u = ui.clone();
        ui.nav_videos.connect_clicked(move |_| u.browse(None, SidebarFilter::Videos));
    }
    {
        let u = ui.clone();
        ui.nav_apple.connect_clicked(move |_| u.browse(None, SidebarFilter::AppleAndRaw));
    }
    {
        let u = ui.clone();
        ui.nav_conv.connect_clicked(move |_| u.open_converter_view());
    }
    let u = ui.clone();
    refresh.connect_clicked(move |_| u.scan_albums(true));
    let u = ui.clone();
    ui.more.connect_clicked(move |_| {
        let mut n = 0;
        while u.gallery_grid.child_at_index(n).is_some() { n += 1; }
        u.append_photos(n as usize);
    });
    for (b,moving) in [(copy,false),(move_file,true)] {
        let u = ui.clone();
        let p = pop.clone();
        b.connect_clicked(move |_| {p.popdown();u.transfer_current(moving);});
    }
    let open_dialog_fn = {
        let u = ui.clone();
        Rc::new(move || {
            let dlg = FileDialog::builder().title("Medya Dosyası Seç").build();
            let u2 = u.clone();
            dlg.open(Some(&u.shell.window), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        u2.open_target(&p);
                    }
                }
            });
        })
    };
    {
        let f = open_dialog_fn.clone();
        btn_open_file.connect_clicked(move |_| f());
    }
    {
        let f = open_dialog_fn.clone();
        empty_btn.connect_clicked(move |_| f());
    }

    // Navigation & toolbar
    { let u = ui.clone(); btn_prev.connect_clicked(move |_| u.navigate_delta(-1)); }
    { let u = ui.clone(); btn_next.connect_clicked(move |_| u.navigate_delta(1)); }
    { let u = ui.clone(); ui.btn_live.connect_clicked(move |_| u.toggle_live_photo()); }
    {
        let u = ui.clone();
        ui.btn_raw_mode.connect_clicked(move |_| {
            let msg = if u.state.borrow().current_is_preview {
                "Tam çözünürlüklü RAW arka planda çözülüyor (libraw/ffmpeg)."
            } else {
                "Tam çözünürlüklü RAW görüntüsü aktif."
            };
            u.shell.show_toast(msg, "info");
        });
    }
    {
        let u = ui.clone();
        btn_to_conv.connect_clicked(move |_| {
            if let Some(it) = u.current_item() {
                u.enqueue_convert_item(it.path.clone(), it.live_video.clone());
                u.set_convert_category(if it.kind.is_video() {
                    ConvertCategory::Video
                } else {
                    ConvertCategory::Photo
                });
            }
            u.open_converter_view();
        });
    }
    {
        let u = ui.clone();
        ui.btn_drop.connect_clicked(move |_| {
            if let Some(it) = u.current_item() {
                match send_to_borudrop(&[it.path], "boru-kurtgozu") {
                    Ok(m) => u.shell.show_toast(&m, "ok"),
                    Err(e) => u.shell.show_toast(&e, "danger"),
                }
            }
        });
    }
    let launch_mpv = {
        let u = ui.clone();
        Rc::new(move || {
            if let Some(it) = u.current_item() {
                u.media_stream.pause();
                let sp = u.state.borrow().video_speed;
                let mut args = vec!["--hwdec=auto".to_string(), "--force-window=yes".to_string()];
                if (sp - 1.0).abs() > 0.01 {
                    args.push(format!("--speed={sp:.2}"));
                }
                args.push(it.path.display().to_string());
                match spawn_detached("mpv", &args, None) {
                    Ok(()) => u.shell.show_toast("mpv donanım hızlandırmalı başlatıldı.", "ok"),
                    Err(e) => u.shell.show_toast(&e, "danger"),
                }
            }
        })
    };
    { let lm = launch_mpv.clone(); ui.btn_mpv.connect_clicked(move |_| lm()); }
    { let lm = launch_mpv.clone(); err_mpv.connect_clicked(move |_| lm()); }
    {
        let rev = ui.filmstrip_revealer.clone();
        ui.btn_filmstrip_toggle.connect_clicked(move |_| {
            rev.set_reveal_child(!rev.reveals_child());
        });
    }
    {
        let rev = ui.info_revealer.clone();
        ui.btn_info_toggle.connect_clicked(move |_| {
            rev.set_reveal_child(!rev.reveals_child());
        });
    }
    { let u = ui.clone(); ui.btn_fullscreen.connect_clicked(move |_| u.toggle_fullscreen()); }

    // Photo transforms & zoom
    {
        let u = ui.clone();
        btn_rot_ccw.connect_clicked(move |_| {
            u.state.borrow_mut().transform.rotate_ccw();
            u.render_photo();
        });
    }
    {
        let u = ui.clone();
        btn_rot_cw.connect_clicked(move |_| {
            u.state.borrow_mut().transform.rotate_cw();
            u.render_photo();
        });
    }
    {
        let u = ui.clone();
        btn_flip_h.connect_clicked(move |_| {
            u.state.borrow_mut().transform.toggle_flip_h();
            u.render_photo();
        });
    }
    {
        let u = ui.clone();
        btn_flip_v.connect_clicked(move |_| {
            u.state.borrow_mut().transform.toggle_flip_v();
            u.render_photo();
        });
    }
    { let u = ui.clone(); btn_save.connect_clicked(move |_| u.save_current_transform(false)); }
    { let u = ui.clone(); btn_save_as.connect_clicked(move |_| u.save_current_transform(true)); }
    {
        let u = ui.clone();
        btn_reset_tf.connect_clicked(move |_| {
            u.state.borrow_mut().transform.reset();
            u.render_photo();
        });
    }
    { let u = ui.clone(); ui.btn_fit.connect_clicked(move |_| u.set_fit_mode()); }
    { let u = ui.clone(); ui.btn_100.connect_clicked(move |_| u.set_zoom_pct(100.0)); }
    {
        let u = ui.clone();
        ui.zoom_scale.connect_value_changed(move |sc| {
            if u.zoom_guard.get() {
                return;
            }
            u.set_zoom_pct(sc.value());
        });
    }
    {
        let u = ui.clone();
        ui.anim_pill.connect_clicked(move |b| {
            let (play, gen) = {
                let mut st = u.state.borrow_mut();
                st.anim_playing = !st.anim_playing;
                (st.anim_playing, st.anim_gen)
            };
            b.set_label(if play { "⏸ GIF" } else { "▶ GIF" });
            if play {
                u.schedule_next_anim_frame(gen);
            }
        });
    }

    // Pan drag & scroll-wheel zoom & double-click Fit↔1:1 on photo viewport
    {
        let drag = GestureDrag::new();
        let origin: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.0, 0.0)));
        let sc = ui.photo_scroll.clone();
        let o1 = origin.clone();
        drag.connect_drag_begin(move |_, _, _| {
            o1.set((sc.hadjustment().value(), sc.vadjustment().value()));
        });
        let sc2 = ui.photo_scroll.clone();
        drag.connect_drag_update(move |_, dx, dy| {
            let (ox, oy) = origin.get();
            sc2.hadjustment().set_value(ox - dx);
            sc2.vadjustment().set_value(oy - dy);
        });
        ui.photo_scroll.add_controller(drag);
    }
    {
        let scroll = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
        let u = ui.clone();
        scroll.connect_scroll(move |_, _, dy| {
            if u.state.borrow().current_image.is_none() {
                return glib::Propagation::Proceed;
            }
            let cur = if u.state.borrow().fit_mode {
                u.zoom_scale.value()
            } else {
                u.state.borrow().zoom_pct
            };
            let next = if dy < 0.0 { cur * 1.15 } else { cur / 1.15 };
            u.set_zoom_pct(next);
            glib::Propagation::Stop
        });
        ui.photo_scroll.add_controller(scroll);
    }
    {
        let click = GestureClick::new();
        let u = ui.clone();
        click.connect_released(move |_, n_press, _, _| {
            if n_press == 2 {
                if u.state.borrow().fit_mode {
                    u.set_zoom_pct(100.0);
                } else {
                    u.set_fit_mode();
                }
            }
        });
        ui.photo_scroll.add_controller(click);
    }

    // Video controls & automatic ffmpeg preview fallback on GStreamer error
    {
        let u = ui.clone();
        ui.btn_play.connect_clicked(move |_| {
            if u.media_stream.is_playing() {
                u.media_stream.pause();
                u.btn_play.set_label("▶");
            } else {
                u.media_stream.play();
                u.btn_play.set_label("⏸");
            }
        });
    }
    { let u = ui.clone(); btn_step_back.connect_clicked(move |_| u.step_video_frame(-1)); }
    { let u = ui.clone(); btn_step_fwd.connect_clicked(move |_| u.step_video_frame(1)); }
    {
        let u = ui.clone();
        btn_back5.connect_clicked(move |_| {
            let t = (u.media_stream.timestamp() - 5_000_000).max(0);
            u.media_stream.seek(t);
        });
    }
    {
        let u = ui.clone();
        btn_fwd5.connect_clicked(move |_| {
            let dur = u.media_stream.duration();
            let t = (u.media_stream.timestamp() + 5_000_000).min(if dur > 0 { dur } else { i64::MAX });
            u.media_stream.seek(t);
        });
    }
    {
        let u = ui.clone();
        ui.seek_scale.connect_value_changed(move |sc| {
            if u.state.borrow().seek_guard {
                return;
            }
            let us = (sc.value() * 1_000_000.0).round() as i64;
            u.media_stream.seek(us.max(0));
        });
    }
    {
        let u = ui.clone();
        ui.btn_loop.connect_clicked(move |b| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.video_loop = !st.video_loop;
                st.video_loop
            };
            u.media_stream.set_loop(next);
            if next {
                b.add_css_class("boru-btn-primary");
            } else {
                b.remove_css_class("boru-btn-primary");
            }
        });
    }
    for (sp, b) in &ui.speed_btns {
        let u = ui.clone();
        let sp_v = *sp;
        b.connect_clicked(move |_| u.trigger_video_speed(sp_v));
    }
    {
        let u = ui.clone();
        ui.btn_mute.connect_clicked(move |b| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.video_muted = !st.video_muted;
                st.video_muted
            };
            u.media_stream.set_muted(next);
            b.set_label(if next { "🔇" } else { "🔊" });
        });
    }
    {
        let u = ui.clone();
        ui.vol_scale.connect_value_changed(move |sc| {
            let v = (sc.value() / 100.0).clamp(0.0, 1.0);
            u.state.borrow_mut().video_volume = v;
            u.media_stream.set_volume(v);
        });
    }
    {
        let u = ui.clone();
        ui.media_stream.connect_error_notify(move |ms| {
            let Some(err) = ms.error() else { return };
            let (already, gen, tx) = {
                let mut st = u.state.borrow_mut();
                let a = st.video_fallback_attempted;
                st.video_fallback_attempted = true;
                (a, st.load_gen, st.tx.clone())
            };
            if already {
                u.lbl_error_title.set_label("Video oynatılamadı");
                u.lbl_error_detail.set_label(err.message());
                u.stage_stack.set_visible_child_name("error");
                return;
            }
            if let Some(item) = u.current_item() {
                u.shell
                    .show_toast("Kodek için FFmpeg önizlemesi hazırlanıyor…", "warn");
                thread::spawn(move || match transcode_video_preview(&item.path, 1.0) {
                    Ok(out) => {
                        let _ = tx.send(BgMsg::VideoPreviewReady {
                            gen,
                            preview_path: out,
                            speed: 1.0,
                            was_fallback: true,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BgMsg::VideoPreviewFailed { gen, err: e });
                    }
                });
            }
        });
    }

    // Periodic video seek/timecode sync (200ms)
    {
        let u = ui.clone();
        glib::timeout_add_local(Duration::from_millis(200), move || {
            if u.state.borrow().in_converter {
                return glib::ControlFlow::Continue;
            }
            let dur_us = u.media_stream.duration();
            if dur_us > 0 {
                let cur_s = (u.media_stream.timestamp().max(0) as f64) / 1_000_000.0;
                let dur_s = (dur_us as f64) / 1_000_000.0;
                u.state.borrow_mut().seek_guard = true;
                u.seek_scale.set_range(0.0, dur_s.max(0.1));
                u.seek_scale.set_value(cur_s.min(dur_s));
                u.state.borrow_mut().seek_guard = false;
                u.lbl_time
                    .set_label(&format!("{} / {}", format_duration(cur_s), format_duration(dur_s)));
            }
            glib::ControlFlow::Continue
        });
    }

    // Converter signals
    {
        let u = ui.clone();
        ui.seg_single.connect_clicked(move |_| {
            u.state.borrow_mut().conv_batch_mode = false;
            u.seg_single.add_css_class("boru-seg-btn-active");
            u.seg_batch.remove_css_class("boru-seg-btn-active");
        });
    }
    {
        let u = ui.clone();
        ui.seg_batch.connect_clicked(move |_| {
            u.state.borrow_mut().conv_batch_mode = true;
            u.seg_batch.add_css_class("boru-seg-btn-active");
            u.seg_single.remove_css_class("boru-seg-btn-active");
        });
    }
    {
        let u = ui.clone();
        btn_add_cur.connect_clicked(move |_| {
            if let Some(it) = u.current_item() {
                u.enqueue_convert_item(it.path, it.live_video);
            }
        });
    }
    {
        let u = ui.clone();
        btn_add_files.connect_clicked(move |_| {
            let dlg = FileDialog::builder().title("Dönüştürülecek Dosyaları Seç").build();
            let u2 = u.clone();
            dlg.open_multiple(Some(&u.shell.window), gio::Cancellable::NONE, move |res| {
                if let Ok(list) = res {
                    for i in 0..list.n_items() {
                        if let Some(obj) = list.item(i) {
                            if let Ok(file) = obj.downcast::<gio::File>() {
                                if let Some(p) = file.path() {
                                    u2.enqueue_convert_item(p, None);
                                }
                            }
                        }
                    }
                }
            });
        });
    }
    {
        let u = ui.clone();
        btn_add_folder.connect_clicked(move |_| {
            let dlg = FileDialog::builder().title("Klasördeki Tüm Medyaları Ekle").build();
            let u2 = u.clone();
            dlg.select_folder(Some(&u.shell.window), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(dir) = file.path() {
                        let (_, items, _) = discover_media(&dir);
                        for it in items {
                            u2.enqueue_convert_item(it.path, it.live_video);
                        }
                    }
                }
            });
        });
    }
    {
        let u = ui.clone();
        btn_clear_q.connect_clicked(move |_| {
            u.state.borrow_mut().conv_queue.clear();
            u.rebuild_convert_queue();
            u.update_nav_active();
        });
    }
    { let u = ui.clone(); ui.cat_photo_btn.connect_clicked(move |_| u.set_convert_category(ConvertCategory::Photo)); }
    { let u = ui.clone(); ui.cat_video_btn.connect_clicked(move |_| u.set_convert_category(ConvertCategory::Video)); }
    { let u = ui.clone(); ui.cat_audio_btn.connect_clicked(move |_| u.set_convert_category(ConvertCategory::Audio)); }
    {
        let u = ui.clone();
        ui.conv_quality_scale.connect_value_changed(move |sc| {
            let q = sc.value().round().clamp(1.0, 100.0) as u8;
            u.state.borrow_mut().conv_quality = q;
            u.conv_quality_lbl.set_label(&format!("{q}%"));
        });
    }
    {
        let u = ui.clone();
        ui.sw_exif.connect_state_set(move |_, active| {
            u.state.borrow_mut().conv_preserve_exif = active;
            glib::Propagation::Proceed
        });
    }
    {
        let u = ui.clone();
        ui.sw_strip_gps.connect_state_set(move |_, active| {
            u.state.borrow_mut().conv_strip_gps = active;
            glib::Propagation::Proceed
        });
    }
    {
        let u = ui.clone();
        ui.sw_hdr_sdr.connect_state_set(move |_, active| {
            u.state.borrow_mut().conv_hdr_to_sdr = active;
            glib::Propagation::Proceed
        });
    }
    {
        let u = ui.clone();
        btn_pick_out.connect_clicked(move |_| {
            let dlg = FileDialog::builder().title("Çıktı Klasörünü Seç").build();
            let u2 = u.clone();
            dlg.select_folder(Some(&u.shell.window), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(dir) = file.path() {
                        u2.lbl_conv_out_dir.set_label(&dir.display().to_string());
                        u2.state.borrow_mut().conv_output_dir = Some(dir);
                    }
                }
            });
        });
    }
    {
        let u = ui.clone();
        btn_reset_out.connect_clicked(move |_| {
            u.state.borrow_mut().conv_output_dir = None;
            u.lbl_conv_out_dir
                .set_label("Kaynak dosyanın yanına (çakışmasız)");
        });
    }
    { let u = ui.clone(); ui.btn_conv_start.connect_clicked(move |_| u.start_conversion()); }
    {
        let u = ui.clone();
        ui.btn_conv_open_out.connect_clicked(move |_| {
            if let Some(dir) = u.state.borrow().conv_last_output_dir.clone() {
                let _ = spawn_detached("boru-files", &[dir.display().to_string()], None);
            }
        });
    }

    // Drag & Drop anywhere on window
    {
        let drop = DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let u = ui.clone();
        drop.connect_drop(move |_, val, _, _| {
            if let Ok(fl) = val.get::<gdk::FileList>() {
                for f in fl.files() {
                    if let Some(p) = f.path() {
                        if p.is_dir() || is_supported_media(&p) {
                            u.open_target(&p);
                            return true;
                        }
                    }
                }
            }
            false
        });
        root.add_controller(drop);
    }

    // Keyboard shortcuts
    {
        let key_ctrl = EventControllerKey::new();
        let u = ui.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            let shift = mods.contains(ModifierType::SHIFT_MASK);
            let ctrl = mods.contains(ModifierType::CONTROL_MASK);
            match key {
                Key::Left => { u.navigate_delta(-1); glib::Propagation::Stop }
                Key::Right => { u.navigate_delta(1); glib::Propagation::Stop }
                Key::space => {
                    if u.current_item().map(|i| i.kind.is_video()).unwrap_or(false) {
                        if u.media_stream.is_playing() {
                            u.media_stream.pause();
                            u.btn_play.set_label("▶");
                        } else {
                            u.media_stream.play();
                            u.btn_play.set_label("⏸");
                        }
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
                Key::F11 | Key::f | Key::F => { u.toggle_fullscreen(); glib::Propagation::Stop }
                Key::Escape => {
                    if u.state.borrow().fullscreen {
                        u.toggle_fullscreen();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
                Key::r | Key::R if !ctrl => {
                    if shift {
                        u.state.borrow_mut().transform.rotate_ccw();
                    } else {
                        u.state.borrow_mut().transform.rotate_cw();
                    }
                    u.render_photo();
                    glib::Propagation::Stop
                }
                Key::h | Key::H => {
                    u.state.borrow_mut().transform.toggle_flip_h();
                    u.render_photo();
                    glib::Propagation::Stop
                }
                Key::v | Key::V => {
                    u.state.borrow_mut().transform.toggle_flip_v();
                    u.render_photo();
                    glib::Propagation::Stop
                }
                Key::l | Key::L => { u.toggle_live_photo(); glib::Propagation::Stop }
                Key::i | Key::I => {
                    u.info_revealer.set_reveal_child(!u.info_revealer.reveals_child());
                    glib::Propagation::Stop
                }
                Key::t | Key::T => {
                    u.filmstrip_revealer.set_reveal_child(!u.filmstrip_revealer.reveals_child());
                    glib::Propagation::Stop
                }
                Key::plus | Key::equal | Key::KP_Add => {
                    let cur = if u.state.borrow().fit_mode { u.zoom_scale.value() } else { u.state.borrow().zoom_pct };
                    u.set_zoom_pct(cur * 1.15);
                    glib::Propagation::Stop
                }
                Key::minus | Key::KP_Subtract => {
                    let cur = if u.state.borrow().fit_mode { u.zoom_scale.value() } else { u.state.borrow().zoom_pct };
                    u.set_zoom_pct(cur / 1.15);
                    glib::Propagation::Stop
                }
                Key::_0 | Key::KP_0 => { u.set_fit_mode(); glib::Propagation::Stop }
                Key::_1 | Key::KP_1 => { u.set_zoom_pct(100.0); glib::Propagation::Stop }
                Key::comma => { u.step_video_frame(-1); glib::Propagation::Stop }
                Key::period => { u.step_video_frame(1); glib::Propagation::Stop }
                Key::s | Key::S if ctrl => { u.save_current_transform(false); glib::Propagation::Stop }
                _ => glib::Propagation::Proceed,
            }
        });
        shell.window.add_controller(key_ctrl);
    }

    // Drain background channel on main loop (32ms)
    {
        let u = ui.clone();
        glib::timeout_add_local(Duration::from_millis(32), move || {
            while let Ok(msg) = rx.try_recv() {
                u.handle_bg_msg(msg);
            }
            glib::ControlFlow::Continue
        });
    }

    // Clean shutdown of media streams
    {
        let u = ui.clone();
        shell.window.connect_close_request(move |_| {
            u.stop_streams();
            glib::Propagation::Proceed
        });
    }

    // Initial load
    ui.rebuild_target_buttons();
    ui.rebuild_convert_queue();
    ui.scan_albums(initial_path.is_none());
    if let Some(p) = initial_path { ui.open_target(&p); }
    shell.present();
}
