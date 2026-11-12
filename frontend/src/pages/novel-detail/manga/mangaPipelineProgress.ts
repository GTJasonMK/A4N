export interface MangaTabProps {
  onDirtyChange?: (dirty: boolean) => void;
  projectId: number;
  canEditManga?: boolean;
  onSnapshotRefresh?: () => void;
  standalone?: boolean;
  snapshotChapters?: import("../../../api/project").SourceSnapshotChapterIndex[];
  assetProjectId?: number;
  imageProjectIds?: number[];
  /** 当前章节（写作桌联动用）。设置后跳过左侧章节列表，直接显示该章节的漫画详情。 */
  fixedChapter?: import("../shared").ChapterRow | null;
}
