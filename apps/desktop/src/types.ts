export type Meta = {
  title: string | null;
  artist: string | null;
  album: string | null;
  year: number | null;
  label: string | null;
  catalog: string | null;
  bpm: number | null;
};

export type TypeProfile = {
  font: string;
  weight: string;
  size: number;
  color: string;
  align: string;
  lines: number;
  /** Aspecto por familia (contrato de familias); ausente en sidecas previos. */
  lyric_style?: string;
  palette?: string;
  underline?: string;
  backdrop_palette?: string;
  backdrop_color?: string;
  backdrop_glow?: string;
  backdrop_intensity?: number;
  backdrop_direction?: string;
};

export type FamilyTypeProfiles = Partial<Record<string, TypeProfile>>;

export type MetaOverride = {
  color: string | null;
};

export type Params = {
  ficha: string;
  format: string;
  template: string | null;
  font: string;
  lyric_style: string;
  palette: string;
  underline: string;
  highlight: string;
  artwork_path: string | null;
  artwork_none: boolean;
  artwork_focus_x: number;
  artwork_focus_y: number;
  artwork_zoom: number;
  artwork_fit: string;
  backdrop_palette: string;
  backdrop_color: string;
  backdrop_glow: string;
  backdrop_intensity: number;
  backdrop_direction: string;
  badge_path: string | null;
  editorial_logo_path: string | null;
  editorial_show_logo: boolean;
  editorial_logo_scale: number;
  editorial_logo_x: number;
  editorial_logo_y: number;
  logo_customized: boolean;
  editorial_lyric_offset: number;
  editorial_palette: string;
  editorial_bg: string;
  editorial_support: string;
  editorial_accent: string;
  editorial_show_artist: boolean;
  photo_text_enabled: boolean;
  photo_text_offset_x: number;
  photo_text_offset_y: number;
  editorial_photo_text: string;
  editorial_show_cover: boolean;
  editorial_cover_scale: number;
  editorial_cover_x: number;
  editorial_cover_y: number;
  editorial_title_scale: number;
  editorial_artist_scale: number;
  editorial_timeline_scale: number;
  editorial_meta_h_album: number;
  editorial_meta_h_label: number;
  editorial_meta_h_year: number;
  editorial_meta_v_album: number;
  editorial_meta_v_label: number;
  editorial_meta_v_year: number;
  meta_group_x: number;
  meta_group_y: number;
  meta_group_scale: number;
  meta_overrides: Record<string, MetaOverride>;
  end_screen_enabled: boolean;
  end_screen_duration: number;
  tiktok_end_screen_enabled: boolean;
  tiktok_end_screen_duration: number;
  end_screen_show_subscribe_video: boolean;
  end_screen_message: string;
  end_screen_cta: string;
  end_screen_show_logo: boolean;
  end_screen_show_message: boolean;
  end_screen_show_cta: boolean;
  end_screen_show_zones: boolean;
  end_screen_audio_fade: boolean;
  end_screen_transition: string;
  end_screen_bg: string;
  end_screen_text: string;
  end_screen_accent: string;
  end_screen_video_label: string;
  end_screen_playlist_label: string;
  lyric_size: number;
  lyric_weight: string;
  lyric_color: string;
  lyric_align: string;
  lyric_line_height: number;
  lyric_lines: number;
  lyric_gap: number;
  lyric_tracking: number;
  artwork_h_focus_x: number | null;
  artwork_h_focus_y: number | null;
  artwork_h_zoom: number | null;
  family_profiles: FamilyTypeProfiles;
  clip_from: number | null;
  clip_to: number | null;
};

export type FormatSnapshot = {
  params: Params;
  fps: number;
};

export type FormatProfiles = Record<string, FormatSnapshot>;

export type TemplateOption = {
  id: string;
  name: string;
  format: string;
  family: string;
  has_ficha: boolean;
  counterpart: string;
  gradient: boolean;
  editorial: boolean;
  has_artwork: boolean;
  has_wordmark: boolean;
  has_cover: boolean;
  has_logo: boolean;
  glossy: boolean;
  panel_gradient: boolean;
  has_artwork_fit: boolean;
  hidden: boolean;
  framing: boolean;
  fonts: string[];
  default_font: string | null;
  default_lyric_style: string | null;
  default_palette: string | null;
  default_underline: string | null;
  default_ficha: string | null;
  default_highlight: string | null;
  default_backdrop_palette: string | null;
  default_editorial_palette: string | null;
  default_logo_scale: number | null;
  default_logo_x: number | null;
  default_logo_y: number | null;
  default_lyric_size: number | null;
  default_lyric_align: string | null;
  default_lyric_weight: string | null;
  default_lyric_line_height: number | null;
  default_lyric_lines: number | null;
  default_lyric_gap: number | null;
  default_lyric_tracking: number | null;
  default_lyric_color: string | null;
};

export type EditorialPalette = {
  id: string;
  name: string;
  background: string;
  support: string;
  accent: string;
};

export type FontOption = {
  id: string;
  label: string;
  base_weight: number;
  weights: number[];
  families: string[];
};
export type FontCatalog = { bundled: FontOption[]; system: string[] };

export type RegionBox = { x: number; y: number; w: number; h: number };
export type EditorLine = {
  text: string;
  start_ms: number | null;
  end_ms: number | null;
  effective_end_ms?: number | null;
  blank: boolean;
};

export type GapChange = {
  index: number;
  target: "start" | "end";
  from: number | null;
  to: number;
};

export type GapPlan = {
  lines: EditorLine[];
  changes: GapChange[];
  large_gaps: number[];
  unresolved: number[];
};

export type MarkAction =
  | { kind: "mark"; index: number; field: "start" | "end" }
  | { kind: "snapshot"; lines: EditorLine[] };
export type LyricsState = {
  lines: EditorLine[];
  lyrics: string;
  source: "tag" | "manual";
  has_tag: boolean;
  has_manual: boolean;
  verses: number;
  synced: number;
  stanzas: number;
  first_line: string | null;
};
export type ApplyResult = { wordmark: RegionBox; warnings: string[] };
export type ResetResult = {
  meta: Meta;
  params: Params;
  fps: number;
  format_profiles: FormatProfiles;
  has_cover: boolean;
  has_badge: boolean;
  wordmark: RegionBox;
  warnings: string[];
};
export type TagSaveResult = {
  state: LyricsState;
  backup: string;
  audio_cleared: boolean;
  warnings: string[];
};

export type ProjectView = {
  path: string;
  title: string | null;
  duration_ms: number;
  has_lyrics: boolean;
  has_cover: boolean;
  has_audio_cover: boolean;
  has_badge: boolean;
  verses: number;
  synced: number;
  stanzas: number;
  first_line: string | null;
  meta: Meta;
  params: Params;
  fps: number;
  format_profiles: FormatProfiles;
  audio_bpm: number | null;
  lyrics_source: "tag" | "manual";
  has_tag_lyrics: boolean;
  has_manual_lyrics: boolean;
  marks_ms: number[];
  wordmark: { x: number; y: number; w: number; h: number };
  sidecar_warning: string | null;
};

export type RockolaLine = {
  text: string;
  start_ms: number | null;
  end_ms: number | null;
  blank: boolean;
};

export type RockolaSegment = {
  start_ms: number;
  end_ms: number;
  meta: Meta;
  artwork_path: string | null;
  artist_photo_path: string | null;
  lyric_lines: RockolaLine[];
};

export type RockolaCue = {
  start_ms: number;
  end_ms: number;
  image_path: string;
  caption: string | null;
};

export type RockolaProject = {
  schema: number;
  kind: string;
  audio: { path: string; duration_ms: number };
  template: { id: string; params: Record<string, unknown> };
  render: { width: number; height: number; fps: number; crf: number };
  segments: RockolaSegment[];
  photo_cues: RockolaCue[];
};

export type RockolaView = {
  project: RockolaProject;
  path: string;
  base_dir: string;
  audio_path: string;
  missing: string[];
  warnings: string[];
};

export type ClipSummary = {
  out: string;
  frames: number;
  frames_expected: number;
  elapsed_s: number;
  fps: number;
  compose_ms: number;
  write_ms: number;
  size_bytes: number;
  warnings: string[];
};
