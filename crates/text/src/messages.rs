//! The table: every user-facing string, one row per message.
//!
//! A row is `Variant = [English, Russian]`. The variant is the key, the pair is the translation, and
//! the array length is [`Lang::COUNT`], so adding a language breaks every row until it is filled in.
//! Rows are grouped by the surface that draws them; the group comment is a reading aid, not data.

use crate::Lang;

messages! {
    // ── The table's own tests ───────────────────────────────────────────────
    TestPair = ["{} and {}", "{} и {}"],
    TestPointOne = ["{} point", "{} точка"],
    TestPointFew = ["{} points", "{} точки"],
    TestPointMany = ["{} points", "{} точек"],









    // ── Header and file menu ────────────────────────────────────────────────
    HeaderHome = ["Home", "Главная"],
    HeaderSave = ["Save", "Сохранить"],
    HeaderUndo = ["Undo", "Отменить"],
    HeaderNothingToUndo = ["Nothing to undo", "Нечего отменять"],
    HeaderRedo = ["Redo", "Повторить"],
    HeaderNothingToRedo = ["Nothing to redo", "Нечего повторять"],
    HeaderNewScene = ["New scene", "Новая сцена"],
    HeaderUnsaved = ["Unsaved changes", "Есть несохранённые изменения"],
    HeaderCloseTab = ["Close the tab", "Закрыть вкладку"],
    CollapseAllPanels = ["Collapse all panels", "Свернуть все панели"],
    ExpandAllPanels = ["Expand all panels", "Развернуть все панели"],
    HideAllPanels = ["Hide all panels", "Скрыть все панели"],
    ShowAllPanels = ["Show all panels", "Показать все панели"],
    FoldRibbon = ["Fold the ribbon", "Свернуть ленту"],
    UnfoldRibbon = ["Unfold the ribbon", "Развернуть ленту"],
    ExpandPanel = ["Expand panel", "Развернуть панель"],
    File = ["File", "Файл"],
    MenuNew = ["New", "Новый"],
    MenuOpen = ["Open…", "Открыть…"],
    MenuImport = ["Import", "Импорт"],
    MenuImportModel = ["3D model…", "3D-модель…"],
    MenuImportProject = ["K3 project…", "Проект К3…"],
    MenuImportBasis = ["Basis document…", "Документ Базис…"],
    MenuSave = ["Save", "Сохранить"],
    MenuSaveAs = ["Save As…", "Сохранить как…"],
    MenuSaveViewportPicture = ["Save viewport picture…", "Сохранить изображение вида…"],
    MenuExport = ["Export", "Экспорт"],
    MenuExportMesh = ["Mesh…", "Сетка…"],
    MenuCloseTab = ["Close tab", "Закрыть вкладку"],
    MenuExit = ["Exit", "Выход"],
    Untitled = ["Untitled", "Без имени"],
    CloseTitle = ["Close “{}”?", "Закрыть «{}»?"],
    CloseBody = [
        "This scene has unsaved changes. Closing the tab discards them.",
        "В сцене есть несохранённые изменения. Закрытие вкладки отбросит их."
    ],
    DiscardAndClose = ["Discard and close", "Отбросить и закрыть"],
    QuitOneBody = [
        "One open scene has unsaved changes. Quitting discards them.",
        "В одной открытой сцене есть несохранённые изменения. Выход отбросит их."
    ],
    QuitManyOne = ["{} open scene has unsaved changes. Quitting discards them.", "{} открытая сцена содержит несохранённые изменения. Выход отбросит их."],
    QuitManyFew = ["{} open scenes have unsaved changes. Quitting discards them.", "{} открытые сцены содержат несохранённые изменения. Выход отбросит их."],
    QuitManyMany = ["{} open scenes have unsaved changes. Quitting discards them.", "{} открытых сцен содержат несохранённые изменения. Выход отбросит их."],
    QuitTitle = ["Quit {}?", "Выйти из {}?"],
    DiscardAndQuit = ["Discard and quit", "Отбросить и выйти"],
    DeleteNodesTitleOne = ["Delete {} object?", "Удалить {} объект?"],
    DeleteNodesTitleFew = ["Delete {} objects?", "Удалить {} объекта?"],
    DeleteNodesTitleMany = ["Delete {} objects?", "Удалить {} объектов?"],
    DeleteNodesBody = [
        "The whole selection is removed in one step. Undo (Ctrl+Z) brings it back.",
        "Всё выделение удаляется за один шаг. Отмена (Ctrl+Z) вернёт его."
    ],
    OpenSceneTitle = ["Open scene", "Открыть сцену"],
    SaveImageAsTitle = ["Save the image as", "Сохранить изображение как"],
    ImageFiles = ["PNG images", "Изображения PNG"],
    ImportModelTitle = ["Import a 3D model", "Импорт 3D-модели"],
    ModelFiles = ["3D models (STL, glTF)", "3D-модели (STL, glTF)"],
    ImportProjectTitle = ["Import a K3 project", "Импорт проекта К3"],
    ImportBasisTitle = ["Import a Basis-Mebelshchik document", "Импорт документа Базис-Мебельщик"],
    ExportMeshTitle = ["Export mesh", "Экспорт сетки"],
    ExportMeshSaveTitle = ["Export mesh as", "Сохранить сетку как"],
    ExportMeshGlbFiles = ["GLB models (glTF 2.0)", "Модели GLB (glTF 2.0)"],
    ExportMeshStlFiles = ["Binary STL models", "Двоичные модели STL"],
    ExportMeshScope = ["Scope", "Область"],
    ExportMeshScopeScene = ["Scene", "Сцена"],
    ExportMeshScopeSelection = ["Selection", "Выделение"],
    ExportMeshScopeSelectionHint = [
        "Select an object to export a selection.",
        "Выделите объект, чтобы экспортировать выделение."
    ],
    ExportMeshFormat = ["Format", "Формат"],
    ExportMeshFormatGlb = ["GLB (glTF 2.0, metres, Y-up)", "GLB (glTF 2.0, метры, Y вверх)"],
    ExportMeshFormatStl = ["STL (binary, millimetres, Z-up)", "STL (двоичный, миллиметры, Z вверх)"],
    ExportMeshAction = ["Export…", "Экспортировать…"],
    ExportMeshWritten = ["Exported {} part(s), {} triangles to {}", "Экспортировано частей: {}, треугольников: {} в {}"],
    ExportMeshNoGeometry = [
        "Nothing to export: the scene has no triangle geometry.",
        "Нечего экспортировать: в сцене нет треугольной геометрии."
    ],
    ExportMeshNoGeometrySelection = [
        "Nothing to export: the selection has no triangle geometry.",
        "Нечего экспортировать: в выделении нет треугольной геометрии."
    ],
    ExportMeshFailed = ["Could not export the mesh: {}", "Не удалось экспортировать сетку: {}"],
    ExportMeshOverwriteTitle = ["Replace existing file?", "Заменить существующий файл?"],
    ExportMeshOverwriteBody = [
        "{} already exists. Replacing it overwrites the file.",
        "{} уже существует. Замена перезапишет файл."
    ],
    ExportMeshOverwriteProceed = ["Replace", "Заменить"],

    StatusImportedOne = ["Imported {} object", "Импортирован {} объект"],
    StatusImportedFew = ["Imported {} objects", "Импортировано {} объекта"],
    StatusImportedMany = ["Imported {} objects", "Импортировано {} объектов"],
    StatusImportRunning = ["Importing {} of {} parts", "Импорт: {} из {} частей"],
    StatusImportNotCarriedOne = ["{} part was not carried", "{} элемент не перенесён"],
    StatusImportNotCarriedFew = ["{} parts were not carried", "{} элемента не перенесены"],
    StatusImportNotCarriedMany = ["{} parts were not carried", "{} элементов не перенесено"],
    ProjectFiles = ["K3 projects", "Проекты К3"],
    BasisFiles = ["Basis documents (b3d, f3d, fr3d)", "Документы Базиса (b3d, f3d, fr3d)"],
    SaveSceneAsTitle = ["Save scene as", "Сохранить сцену как"],
    SceneFiles = ["Scene files", "Сцены"],
    PickFailed = [
        "The system file manager could not be opened.",
        "Не удалось открыть системный файловый менеджер."
    ],
    NoticeNoSettingsLocation = [
        "No workspace settings location; using defaults.",
        "Нет расположения настроек рабочей области; используются значения по умолчанию."
    ],
    NoticeNoSavedSettings = [
        "No saved workspace settings yet; using the defaults.",
        "Сохранённых настроек ещё нет; используются значения по умолчанию."
    ],
    NoticeReadFailed = [
        "Could not read the workspace settings ({}); using defaults.",
        "Не удалось прочитать настройки рабочей области ({}); используются значения по умолчанию."
    ],
    NoticeUnusable = [
        "Could not use the workspace settings ({}); using defaults.",
        "Не удалось применить настройки рабочей области ({}); используются значения по умолчанию."
    ],
    NoticeUnknownPalette = [
        "The saved palette “{}” is unknown to this build; {} is in use.",
        "Сохранённая палитра «{}» неизвестна этой сборке; используется {}."
    ],
    NoticeStandardsReadFailed = [
        "Could not read the workshop standards ({}); the record's numbers are in use.",
        "Не удалось прочитать стандарты мастерской ({}); используются числа из записи."
    ],
    NoticeStandardsUnusable = [
        "Could not use the workshop standards ({}); the record's numbers are in use.",
        "Не удалось применить стандарты мастерской ({}); используются числа из записи."
    ],
    NoticeStandardsInvalid = [
        "The workshop standards are not usable ({}); nothing was saved.",
        "Стандарты мастерской непригодны ({}); ничего не сохранено."
    ],
    NoticeStandardsSaveFailed = [
        "Could not save the workshop standards ({}); the file keeps the previous numbers.",
        "Не удалось сохранить стандарты мастерской ({}); файл сохраняет прежние числа."
    ],

    // ── Status bar ──────────────────────────────────────────────────────────
    LockedStatus = ["Locked · {}", "Заблокировано · {}"],
    StatusSelectionCount = ["Selected: {}", "Выбрано: {}"],
    StatusSize = ["{} × {} × {}", "{} × {} × {}"],
    StatusBanding = ["edge {}", "кромка {}"],
    StatusReady = ["Ready", "Готово"],
    StatusRebuilding = ["Rebuilding…", "Перестроение…"],
    StatusFitted = [
        "The view was fitted to the scene · F frames it again and leaves it to you",
        "Вид подогнан под сцену · F подгоняет снова, и дальше он ваш"
    ],
    StatusRefitted = [
        "Perspective cannot show a view this wide · the view was fitted to the scene",
        "Перспектива не покажет такой широкий вид · вид подогнан под сцену"
    ],
    StatusScale = ["{} %", "{} %"],
    UnlockHint = [
        "Unlock it in the scene tree to move or delete it",
        "Снимите блокировку в дереве сцены, чтобы переместить или удалить"
    ],
    AddingTo = ["Adding to: {}", "Добавление в: {}"],
    CreateAtRoot = ["Create at the scene root again", "Снова создавать в корне сцены"],
    CreateAtRootHint = [
        "The next created node lands at the scene root",
        "Следующий созданный узел попадёт в корень сцены"
    ],
    ContourEdit = ["Contour edit", "Редактирование контура"],
    ContourEditStatusOne = ["Contour edit · {} segment", "Редактирование контура · {} сегмент"],
    ContourEditStatusFew = ["Contour edit · {} segments", "Редактирование контура · {} сегмента"],
    ContourEditStatusMany = ["Contour edit · {} segments", "Редактирование контура · {} сегментов"],
    ContourModifiedSuffix = [" · modified", " · изменён"],
    AlongContour = ["Along contour", "Вдоль контура"],
    FreeMove = ["Free move", "Свободное перемещение"],
    ContourAlongHint = [
        "Drag corners along their segment, or click a corner twice to move it  ·  double-click a side to split  ·  Enter apply  ·  Esc cancel",
        "Перетаскивайте углы вдоль их сегмента или щёлкните угол дважды, чтобы перенести  ·  двойной щелчок по стороне делит её  ·  Enter применить  ·  Esc отмена"
    ],
    ContourFreeHint = [
        "Drag corners freely, or click a corner twice to move it  ·  double-click a side to split  ·  Enter apply  ·  Esc cancel",
        "Перетаскивайте углы свободно или щёлкните угол дважды, чтобы перенести  ·  двойной щелчок по стороне делит её  ·  Enter применить  ·  Esc отмена"
    ],
    DrawStatus = ["Draw · {}{}{}", "Рисование · {}{}{}"],
    PointsSuffixOne = [" · {} point", " · {} точка"],
    PointsSuffixFew = [" · {} points", " · {} точки"],
    PointsSuffixMany = [" · {} points", " · {} точек"],
    DrawArcSuffix = [" · arc", " · дуга"],
    DrawLineSuffix = [" · line", " · линия"],
    SnapTenMillimetres = ["Snap 10 mm  (G)", "Привязка 10 мм  (G)"],
    FinishEnter = ["Finish  (Enter)", "Завершить  (Enter)"],
    ApplyEnter = ["Apply  (Enter)", "Применить  (Enter)"],
    CancelEsc = ["Cancel  (Esc)", "Отмена  (Esc)"],
    DrawHint = [
        "LMB add point  ·  Tab next field  ·  Enter places the point  ·  RMB line/arc  ·  Shift axis lock  ·  Alt ignores snaps  ·  Esc cancel",
        "ЛКМ добавить точку  ·  Tab следующее поле  ·  Enter ставит точку  ·  ПКМ линия/дуга  ·  Shift фиксация оси  ·  Alt игнорирует привязки  ·  Esc отмена"
    ],
    DrawStepFixed = [
        "Click point {} of {} · {} · Esc cancels",
        "Щёлкните точку {} из {} · {} · Esc отменяет"
    ],
    DrawStepPolyline = [
        "{} · click the next point ({} placed) · Enter finishes · Esc cancels",
        "{} · щёлкните следующую точку (поставлено: {}) · Enter завершает · Esc отменяет"
    ],
    PointsLeftCount = ["Points left: {}", "Осталось точек: {}"],
    StepPointsHint = ["{} · {} · Esc cancels", "{} · {} · Esc отменяет"],
    StepPointsReady = ["{} · Esc cancels", "{} · Esc отменяет"],
    PointsThreeFirst = ["Click the first corner of the board", "Щёлкните первый угол панели"],
    PointsThreeEdge = ["Click the other end of the first edge", "Щёлкните второй конец первого ребра"],
    PointsThreeWidth = ["Click the width — the board is built on this click", "Щёлкните ширину — панель построится этим щелчком"],
    PointsRingFirst = ["Click the first corner of the ring", "Щёлкните первый угол контура"],
    PointsRingSecond = ["Click the second point of the ring", "Щёлкните вторую точку контура"],
    PointsRingThird = ["Click the third point to fix the plane", "Щёлкните третью точку, чтобы задать плоскость"],
    PointsRingNext = ["Click the next point, or Finish to close the ring", "Щёлкните следующую точку или «Завершить», чтобы замкнуть контур"],
    BentStepStart = ["Click the start corner", "Щёлкните начало гиба"],
    BentStepHeight = ["Click the height point at that end", "Щёлкните точку высоты у этого торца"],
    BentStepFarEnd = ["Click the opposite end on the chord", "Щёлкните дальний торец на хорде"],
    BentStepBulge = ["Click the bulge point to finish the bent panel", "Щёлкните точку прогиба, чтобы построить гнутую панель"],
    MeasureFirstPoint = [
        "Measure · click the first point  ·  Esc leaves",
        "Измерение · щёлкните первую точку  ·  Esc выходит"
    ],
    MeasureSecondPoint = [
        "Measure · click the second point  ·  Esc leaves",
        "Измерение · щёлкните вторую точку  ·  Esc выходит"
    ],
    MeasureAgain = [
        "Measure · click for a new measurement  ·  Esc leaves",
        "Измерение · щёлкните для нового измерения  ·  Esc выходит"
    ],
    MeasureValue = ["Length {}", "Длина {}"],
    VoidHint = [
        "Niche · point at the empty space  ·  Esc leaves",
        "Ниша · укажите на пустое место  ·  Esc выходит"
    ],
    // The two pulls a number follows: a frame's height and an extrusion's (U133).
    BoxStepHeight = [
        "Move to pull the height, or type it  ·  Enter places it  ·  Esc drops it",
        "Двигайте, чтобы вытянуть высоту, или введите её  ·  Enter ставит  ·  Esc отменяет"
    ],
    ExtrudeStepHeight = [
        "Extrude · drag the arrow or type the height  ·  Enter applies it  ·  Esc drops it",
        "Выдавливание · тяните стрелку или введите высоту  ·  Enter применяет  ·  Esc отменяет"
    ],
    ConeStepHeight = [
        "Cone · set the height  ·  Enter or click continues to top radius  ·  Esc cancels",
        "Конус · задайте высоту  ·  Enter или щелчок переходят к верхнему радиусу  ·  Esc отменяет"
    ],
    ConeStepRadius = [
        "Cone · set the top radius (0 is the apex)  ·  Enter applies it  ·  Esc cancels",
        "Конус · задайте верхний радиус (0 — вершина)  ·  Enter применяет  ·  Esc отменяет"
    ],
    VoidSize = ["Niche {}", "Ниша {}"],
    StatusRow = ["{} panels in the row", "В ряду {} панелей"],
    VoidOutside = [
        "Point at the empty space inside the open product",
        "Укажите на пустое место внутри открытого изделия"
    ],
    VoidUnrepresentable = [
        "The empty space here is not one straight shape; point at a plainer gap",
        "Пустое место здесь не одна прямая форма; укажите на более простой зазор"
    ],
    VoidFootprint = [
        "The open piece's frame is not convex; point at a plainer gap",
        "Контур открытого изделия невыпуклый; укажите на более простой зазор"
    ],
    NavigationStatus = ["Navigation · {}", "Навигация · {}"],
    GestureOrbit = ["Drag in the viewport to orbit  ·  Esc done", "Перетаскивайте в области просмотра для облёта  ·  Esc готово"],
    GesturePan = ["Drag in the viewport to pan  ·  Esc done", "Перетаскивайте в области просмотра для панорамы  ·  Esc готово"],
    GestureZoom = ["Drag vertically to zoom  ·  Esc done", "Перетаскивайте вертикально для масштаба  ·  Esc готово"],
    NavOrbitLabel = ["Orbit  ·  drag in the viewport", "Облёт  ·  перетаскивание в области просмотра"],
    NavPanLabel = ["Pan  ·  drag in the viewport", "Панорама  ·  перетаскивание в области просмотра"],
    NavZoomLabel = ["Zoom  ·  drag vertically", "Масштаб  ·  перетаскивание по вертикали"],
    Gizmo = ["Gizmo", "Гизмо"],
    RollToDegree = ["Roll to {}°", "Крен до {}°"],
    HomeHint = ["Home  ·  back to the axonometric view", "Домой  ·  вернуться к аксонометрии"],
    ProjectionOrthoShort = ["Ortho", "Орто"],
    ProjectionPerspShort = ["Persp", "Персп"],
    OrientationReadout = ["Pitch {} · Yaw {} · Roll {} · {}", "Тангаж {} · Рыскание {} · Крен {} · {}"],
    Move = ["Move", "Перемещение"],
    Select = ["Select", "Выбор"],
    Rotate = ["Rotate", "Вращение"],
    Object = ["Object", "Объект"],
    SelectHint = ["Select: a click picks, a drag draws a band", "Выбор: щелчок выбирает, перетаскивание рисует рамку"],
    MoveHint = [
        "Move freely: drag an axis arrow, a plane square between axes or the centre; no surface snapping",
        "Двигать свободно: тяните стрелку оси, квадрат плоскости или центр; без привязки к поверхностям"
    ],
    ObjectHint = [
        "Move a body: click to take it, move the pointer, click to put it down; it stops at another body",
        "Двигать тело: щелчок берёт его, укажите новое место, щелчок ставит; тело упирается в другое"
    ],
    ObjectHold = [
        "Piece in hand: the pointer moves it, a click puts it down, Esc puts it back",
        "Деталь в руке: указатель её двигает, щелчок ставит, Esc возвращает"
    ],
    RotateHint = ["Turn the selection about its pivot", "Поворачивать выделение вокруг точки вращения"],
    ObjectRotate = ["Turn", "Поворот"],
    ObjectRotateHint = [
        "Turn a body about its pivot: the ring stops where another body stops it",
        "Поворачивать тело вокруг точки вращения: кольцо останавливается там, где его останавливает другое тело"
    ],
    // The axes the free handles and rings follow (U152). The words say «axes» and not
    // «orientation», which the corner cube already owns (`ShowOrientationWidget`).
    Axes = ["Axes", "Оси"],
    AxesGlobal = ["Global", "Глобальные"],
    AxesLocal = ["Local", "Локальные"],
    AxesHint = [
        "The axes the transform handles follow; Shift+Q switches them",
        "Оси, по которым идут ручки преобразования; Shift+Q переключает их"
    ],
    AxesGlobalHint = ["The handles follow the world's axes", "Ручки идут по мировым осям"],
    AxesLocalHint = [
        "The handles follow the selected piece's own axes",
        "Ручки идут по осям выбранного предмета"
    ],
    MeshEditStatusOne = ["Mesh edit · {} vertex selected", "Редактирование сетки · выбрана {} вершина"],
    MeshEditStatusFew = ["Mesh edit · {} vertices selected", "Редактирование сетки · выбрано {} вершины"],
    MeshEditStatusMany = ["Mesh edit · {} vertices selected", "Редактирование сетки · выбрано {} вершин"],
    MeshFaceStatusOne = ["Mesh edit · {} face selected", "Редактирование сетки · выбрана {} грань"],
    MeshFaceStatusFew = ["Mesh edit · {} faces selected", "Редактирование сетки · выбрано {} грани"],
    MeshFaceStatusMany = ["Mesh edit · {} faces selected", "Редактирование сетки · выбрано {} граней"],
    MeshEditHint = [
        "LMB select  ·  Shift/Ctrl add  ·  Esc done  ·  MMB orbit",
        "ЛКМ выбрать  ·  Shift/Ctrl добавить  ·  Esc готово  ·  СКМ облёт"
    ],
    ViewportHint = [
        "LMB select  ·  double-click enter  ·  Esc leave  ·  MMB orbit  ·  Shift+MMB pan  ·  Ctrl+MMB zoom",
        "ЛКМ выбрать  ·  двойной щелчок войти  ·  Esc выйти  ·  СКМ облёт  ·  Shift+СКМ панорама  ·  Ctrl+СКМ масштаб"
    ],

    // ── Side panels and viewport cluster ────────────────────────────────────
    PanelScene = ["Scene", "Сцена"],
    PanelInspector = ["Inspector", "Инспектор"],
    FoldPanel = ["Fold panel", "Свернуть панель"],
    OpenPanel = ["Open the {} panel", "Открыть панель «{}»"],
    Layout = ["Layout", "Раскладка"],
    LayoutOneView = ["One view", "Один вид"],
    LayoutTwoVertical = ["Two vertical", "Два по вертикали"],
    LayoutTwoHorizontal = ["Two horizontal", "Два по горизонтали"],
    LayoutFourViews = ["Four views", "Четыре вида"],
    ViewContent = ["Active view", "Активный вид"],
    ViewContentScene = ["Scene", "Сцена"],
    ViewContentRender = ["Render", "Рендер"],
    ViewsOfMax = ["{} of {} views · drag a border to resize", "{} из {} видов · перетащите границу, чтобы изменить размер"],
    Restore = ["Restore", "Восстановить"],
    Expand = ["Expand", "Развернуть"],
    DisplaySettings = ["Display settings", "Настройки отображения"],
    ViewPreset = ["View preset", "Предустановка вида"],
    DisplayHeading = ["Display", "Отображение"],
    ShowOnScreenDisplay = ["Show the on-screen display", "Показывать экранную информацию"],
    OnScreenDisplayOn = [
        "The corner block names the angles, the projection, the frame rate and the scene's cost",
        "Блок в углу показывает углы, проекцию, частоту кадров и стоимость сцены"
    ],
    OnScreenDisplayOff = [
        "Draw the angles, the projection, the frame rate and the scene's cost in the free corner",
        "Рисовать углы, проекцию, частоту кадров и стоимость сцены в свободном углу"
    ],
    OsdRate = ["{} fps · {} ms", "{} кадр/с · {} мс"],
    OsdScene = ["{} objects · {} triangles", "{} объектов · {} треугольников"],
    OsdRebuild = ["rebuild {} ms", "перестроение {} мс"],
    OsdUpload = ["upload {} ms", "выгрузка {} мс"],
    OsdPick = ["pick {} ms", "выбор {} мс"],
    ShowOrientationWidget = ["Show the orientation cube", "Показывать куб ориентации"],
    OrientationWidgetOn = [
        "The corner cube, its home button and the projection toggle are drawn beside the panels",
        "Куб в углу, кнопка «домой» и переключатель проекции рисуются рядом с панелями"
    ],
    OrientationWidgetOff = [
        "Hide the corner cube, its home button and the projection toggle; the views stay reachable from the cluster",
        "Скрыть куб в углу, кнопку «домой» и переключатель проекции; виды остаются доступны из кластера"
    ],
    AuthoredCameraOwns = ["An authored camera owns the projection", "Проекцию задаёт авторская камера"],
    GridStrength = ["Floor grid", "Сетка пола"],
    EdgesStrength = ["Outlines", "Контуры"],
    ShadowStrength = ["Shadow strength", "Сила тени"],
    GridStrengthHint = [
        "Brightness of the work-plane floor grid; 0 hides it.",
        "Яркость сетки пола; 0 скрывает её."
    ],
    EdgesStrengthHint = [
        "Strength of the form-outline pass; 0 leaves the fill only.",
        "Сила контурной обводки; 0 оставляет только заливку."
    ],
    ShadowStrengthHint = [
        "How far the floor darkens under the shadow the key light casts.",
        "Насколько сильно тень от ключевого света затемняет пол."
    ],
    FloorOpacity = ["Floor opacity", "Непрозрачность пола"],
    FloorOpacityHint = [
        "How solid the floor plate is; below 100 you see what stands under it through the tint, and 0 hides the plate and its shadow.",
        "Насколько плотна плита пола; ниже 100 сквозь неё видно то, что стоит под ней, а 0 скрывает плиту и её тень."
    ],
    CameraSize = ["Camera figure size", "Размер фигуры камеры"],
    CameraSizeHint = [
        "The drawn camera object's fixed world size, in millimetres; it grows on screen as you zoom in.",
        "Фиксированный размер фигуры камеры в миллиметрах; при зуме она растёт на экране."
    ],
    DisplayConfigure = ["Configure…", "Настроить…"],
    DisplayConfigureHint = [
        "Opens Settings › View for the display strengths and the floor's opacity.",
        "Открывает «Настройки › Вид» для силы отображения и непрозрачности пола."
    ],
    ResetDisplay = ["Reset display", "Сбросить отображение"],
    ResetDisplayHint = [
        "Restores the floor grid, outline, ground shadow, floor opacity and camera figure size to 60 / 70 / 40 / 100 / 200 mm.",
        "Возвращает силу сетки пола, контуров, тени, непрозрачность пола и размер фигуры камеры: 60 / 70 / 40 / 100 / 200 мм."
    ],
    SelectionHeading = ["Selection", "Выделение"],
    SelectionWidth = ["Outline width", "Толщина обводки"],
    SelectionWidthHint = [
        "How thick the outline drawn over a picked object is, in points; the pick itself does not change.",
        "Толщина обводки выбранного объекта в пунктах; сам выбор от неё не зависит."
    ],
    SelectionColor = ["Selection colour", "Цвет выделения"],
    SelectionColorHint = [
        "The colour a picked object's outline, edges and tint take; a fresh workspace draws it in cyan.",
        "Цвет обводки, рёбер и тонировки выбранного объекта; новая рабочая область рисует его голубым."
    ],
    ResetSelection = ["Reset selection", "Сбросить выделение"],
    ResetSelectionHint = [
        "Restores the default outline width and the default cyan; the rest of the viewport stays.",
        "Возвращает толщину обводки и голубой цвет по умолчанию; остальные настройки вида не меняются."
    ],
    SectionAdditional = ["Additional", "Дополнительно"],
    WorkPlane = ["Work plane · {}", "Рабочая плоскость · {}"],
    PerspectiveViewHint = [
        "Perspective view; switch to orthographic  (O)",
        "Перспективный вид; переключить на ортогональный  (O)"
    ],
    OrthographicViewHint = [
        "Orthographic view; switch to perspective  (O)",
        "Ортогональный вид; переключить на перспективный  (O)"
    ],

    // ── Machining ───────────────────────────────────────────────────────────
    MachiningClassNotAdmitted = [
        "The class does not allow this machining.",
        "Класс не допускает эту обработку."
    ],
    MachiningClassNoFastening = [
        "The class does not allow a fastener line.",
        "Класс не допускает линию крепёжа."
    ],
    MachiningCutout = ["Cutout", "Вырез"],
    MachiningGroove = ["Groove", "Паз"],
    MachiningMilling = ["Milling", "Фрезеровка"],
    MachiningCategoryCut = ["Cut", "Вырезание"],
    MachiningCategorySlot = ["Slot", "Пазы"],
    GrooveFromFaceB = ["From face B", "От пласти Б"],
    GrooveWholeEdge = ["Whole edge", "Весь торец"],
    GroovePartEdge = ["Part of the edge", "Часть торца"],
    FieldCutter = ["Cutter", "Фреза"],
    CutterWithSize = ["{} · ⌀{}", "{} · ⌀{}"],
    CutterMissing = ["Cutter {} is not in the park", "Фрезы {} нет в парке"],
    GrooveCutBy = ["Cut by", "Режется"],
    GroovePassOne = ["{} pass", "{} проход"],
    GroovePassFew = ["{} passes", "{} прохода"],
    GroovePassMany = ["{} passes", "{} проходов"],
    GrooveNoTool = ["no blade or bit cuts {}", "ни диск, ни фреза не режут {}"],
    GrooveToolKerf = ["kerf {}", "пропил {}"],
    GrooveToolDiameter = ["diameter ⌀{}", "диаметр ⌀{}"],
    GrooveParkTools = ["The park has: {}.", "В парке есть: {}."],
    GrooveParkEmpty = ["The park holds no blade or bit.", "В парке нет ни диска, ни фрезы."],
    MachiningRecordGone = ["The machining record is gone.", "Запись обработки не найдена."],
    GrooveBoundsHint = [
        "Width + offset ≤ {} mm thickness; depth < {} mm; run ≤ {} mm.",
        "Ширина + отступ ≤ {} мм толщины; глубина < {} мм; длина ≤ {} мм."
    ],
    GrooveTooWide = [
        "Width and offset must fit the {} mm thickness.",
        "Ширина и отступ должны укладываться в толщину {} мм."
    ],
    GrooveTooDeep = [
        "Depth must be less than the {} mm available across the end.",
        "Глубина должна быть меньше {} мм до противоположной стороны."
    ],
    GrooveSpanTooLong = [
        "Run must not exceed the {} mm end length.",
        "Длина не должна превышать длину торца {} мм."
    ],
    GrooveEdgeUnsupported = [
        "A groove needs a straight end.",
        "Пазу нужен прямой торец."
    ],
    CutoutBoundsHint = [
        "Core X {}…{} mm, Y {}…{} mm; blind depth under {}.",
        "Ядро X {}…{} мм, Y {}…{} мм; глухая глубина меньше {}."
    ],
    CutoutOutsideCore = [
        "The cutout does not fit the panel core.",
        "Вырез не помещается в сердцевину панели."
    ],
    CutoutBlindDepthLimit = [
        "Blind depth under {} mm.",
        "Глухая глубина меньше {} мм."
    ],
    CutoutDepthTooDeep = [
        "Blind depth must be less than the {} mm thickness.",
        "Глухая глубина должна быть меньше толщины {} мм."
    ],
    MillingOffsetLimit = [
        "Offset 0…{} mm (cutter radius).",
        "Смещение 0…{} мм (радиус фрезы)."
    ],
    MillingOffsetTooLarge = [
        "Offset exceeds the cutter radius of {} mm.",
        "Смещение больше радиуса фрезы {} мм."
    ],
    MillingCutterRadiusUnknown = [
        "The cutter has no diameter, so the offset has no geometric limit.",
        "У фрезы не задан диаметр, поэтому у смещения нет геометрического предела."
    ],
    FastenBoundsHint = [
        "End length {} mm; inset + run ≤ {} mm.",
        "Длина торца {} мм; отступ + длина ≤ {} мм."
    ],
    FastenSpanTooLong = [
        "The row must end inside the {} mm edge.",
        "Линия должна заканчиваться внутри торца длиной {} мм."
    ],
    FastenEdgeUnsupported = [
        "A fastener line needs a straight end.",
        "Линии крепежа нужен прямой торец."
    ],
    MachiningCategoryMill = ["Mill", "Фрезеровка"],
    MachiningFasten = ["Fastener line", "Линия крепёжа"],
    MachiningCategoryFasten = ["Fasten", "Крепёж"],
    SectionFasteners = ["Fasteners", "Крепежи"],
    AddFastenerLine = ["Add a fastener line", "Добавить линию крепёжа"],
    FieldEnd = ["End", "Торец"],
    FieldFastener = ["Fastener", "Крепёж"],
    FieldSpan = ["Runs", "Проходит"],
    FieldInset = ["Inset", "Отступ"],
    FieldRun = ["Length", "Длина"],
    FieldClearance = ["Clearance", "Зазор"],
    FastenWhole = ["The whole end", "Весь торец"],
    FastenBounded = ["A length", "Участок"],
    FastenCleared = ["Up to a clearance", "До зазора"],
    FastenMeasuredFrom = ["Measured from", "Отсчёт от"],
    FastenFromStart = ["the start of the edge", "начала торца"],
    FastenFromFinish = ["the end of the edge", "конца торца"],
    FastenerMissing = ["Record {} is not in the catalogue", "Записи {} нет в каталоге"],
    ShowHideOperation = ["Show or hide this operation", "Показать или скрыть операцию"],
    MoveEarlier = ["Move earlier", "Переместить раньше"],
    MoveLater = ["Move later", "Переместить позже"],
    RemoveOperation = ["Remove operation", "Удалить операцию"],
    AddOperation = ["Add operation", "Добавить операцию"],
    FaceWith = ["Face {}", "Грань {}"],
    EndWith = ["End {}", "Торец {}"],
    EndBottom = ["Bottom", "Нижний"],
    EndRight = ["Right", "Правый"],
    EndTop = ["Top", "Верхний"],
    EndLeft = ["Left", "Левый"],
    EndRear = ["Rear", "Задний"],
    EndFront = ["Front", "Передний"],
    AnchorWith = ["Anchor  {}", "Привязка: {}"],
    Entry = ["Entry", "Вход"],
    Through = ["Through", "Насквозь"],
    Blind = ["Blind", "Глухой"],
    CutoutReshapeHint = [
        "Reshapes this ring in the viewport. Undo restores the stored ring.",
        "Изменяет это кольцо в области просмотра. Отмена вернёт сохранённое кольцо."
    ],
    ArcSuffixOne = [" · {} arc", " · {} дуга"],
    ArcSuffixFew = [" · {} arcs", " · {} дуги"],
    ArcSuffixMany = [" · {} arcs", " · {} дуг"],
    Depth = ["Depth", "Глубина"],
    NotALength = ["Not a length: {}", "Не длина: {}"],
    NotAnAngle = ["Not an angle: {}", "Не угол: {}"],

    // ── Object card ─────────────────────────────────────────────────────────
    ObjectSelectSingle = [
        "Select only this object to edit it or to collapse it.",
        "Выберите только этот объект, чтобы его редактировать или свернуть."
    ],
    VerticesCount = ["Vertices {}", "Вершин: {}"],
    FacesCount = ["Faces {}", "Граней: {}"],
    PrimitiveSourceTruth = [
        "The parameters are the source of truth; the mesh is derived.",
        "Параметры — источник истины; сетка выводится из них."
    ],
    ContourSegmentsCount = ["Contour segments {}", "Сегментов контура: {}"],
    HeightRow = ["Height {}", "Высота: {}"],
    ContourSourceTruth = [
        "The contour and height are the source of truth; the mesh is derived.",
        "Контур и высота — источник истины; сетка выводится из них."
    ],
    PathSegmentsCount = ["Path segments {}", "Сегментов пути: {}"],
    ClosedChain = ["Closed chain", "Замкнутая цепь"],
    OpenChain = ["Open chain", "Разомкнутая цепь"],
    SweepSourceTruth = [
        "The section and the guide are the source of truth; the mesh is derived.",
        "Сечение и направляющая — источник истины; сетка выводится из них."
    ],
    LoftSourceTruth = [
        "The ordered sections are the source of truth; the mesh is derived.",
        "Упорядоченные сечения — источник истины; сетка выводится из них."
    ],
    LoftSection = ["Section {}", "Сечение {}"],
    LoftNote = ["Sections: {}", "Сечения: {}"],
    PathSourceTruth = ["The drawing is the source of truth; it has no mesh yet.", "Чертёж — источник истины; сетки пока нет."],
    MeshSourceTruth = ["Editable as a mesh; undo is its only history.", "Редактируется как сетка; история — только отмена."],
    FieldRadius = ["Radius", "Радиус"],
    FieldTopRadius = ["Top radius", "Верхний радиус"],
    FieldWidth = ["Width", "Ширина"],
    FieldEndAngle = ["End angle", "Конечный угол"],
    PrimitiveRefused = ["The primitive was refused: {}", "Примитив отклонён: {}"],
    FigureRefused = ["The figure was refused: {}", "Фигура отклонена: {}"],
    FieldDepth = ["Depth", "Глубина"],
    FieldBands = ["Bands", "Полосы"],
    EditMesh = ["Edit mesh", "Редактировать сетку"],
    VerticesPlural = ["Vertices", "Вершины"],
    FacesPlural = ["Faces", "Грани"],
    SelectedVerticesCount = ["Selected vertices  {}", "Выбрано вершин: {}"],
    MoreCountOne = ["… and {} more", "… и ещё {}"],
    MoreCountFew = ["… and {} more", "… и ещё {}"],
    MoreCountMany = ["… and {} more", "… и ещё {}"],
    ClickVertexHint = [
        "Click a vertex in the viewport; Shift or Ctrl adds it to the selection.",
        "Щёлкните вершину в области просмотра; Shift или Ctrl добавит её к выделению."
    ],
    SelectedFacesCount = ["Selected faces  {}", "Выбрано граней: {}"],
    ClickFaceHint = [
        "Click a face in the viewport; Shift or Ctrl adds it to the selection.",
        "Щёлкните грань в области просмотра; Shift или Ctrl добавит её к выделению."
    ],
    ObjectContourEditingInViewport = [
        "Editing the contour in the viewport. Apply or cancel in the viewport toolbar.",
        "Контур редактируется в области просмотра. Примените или отмените на панели инструментов области просмотра."
    ],
    DragCornersHint = ["Drag corners in the viewport; double-click a side to split it.", "Перетаскивайте углы в области просмотра; двойной щелчок по стороне делит её."],
    ContourHasArcs = [
        "This contour has arcs; corners cannot describe it, so the text editor is off.",
        "В этом контуре есть дуги; углы не описывают его, поэтому текстовый редактор отключён."
    ],
    ContourTextHint = ["{} points; one per line as `X, Y` in millimetres.", "{} точек; по одной в строке в виде `X, Y` в миллиметрах."],
    ApplyContour = ["Apply contour", "Применить контур"],
    CollapseWarning = [
        "Baking the parameters into a mesh deletes them as parameters. Undo is the only way back.",
        "Превращение параметров в сетку удаляет их как параметры. Вернуть можно только отменой."
    ],
    CollapseToMesh = ["Collapse to mesh", "Свернуть в сетку"],
    CollapseToMeshEllipsis = ["Collapse to mesh…", "Свернуть в сетку…"],
    LineExpectedPoint = ["Line {}: expected `X, Y` in millimetres.", "Строка {}: ожидается `X, Y` в миллиметрах."],
    LineWithError = ["Line {}: {}.", "Строка {}: {}."],
    PrimitiveBadgeMesh = ["Mesh", "Сетка"],
    PrimitiveBadgePrimitive = ["Primitive", "Примитив"],
    PrimitiveBadgeConstructive = ["Constructive", "Конструктив"],
    PrimitiveBadgePath = ["Path", "Путь"],
    PrimitiveBadgeContours = ["Contours", "Контуры"],
    PrimitiveBadgeProfile = ["Profile", "Профиль"],
    ProfileSourceTruth = [
        "The section and the guide are the source of truth; the mesh is derived.",
        "Сечение и направляющая — источник истины; сетка выводится из них."
    ],
    ProfileRefused = ["The profile was refused: {}", "Профиль отклонён: {}"],
    ProfileGroupParameters = ["Parameters", "Параметры"],
    ProfileGroupGeneratrix = ["Generatrix and end treatment", "Образующая и обработка концов"],
    ProfileGroupFinishes = ["Finishes", "Отделка"],
    ProfileGroupGuide = ["Guide", "Направляющая"],
    ProfileGroupSection = ["Section", "Сечение"],
    ProfileGroupEnds = ["Ends", "Обработка концов"],
    ProfileOrientation = ["Tangent angle", "Угол наклона"],
    ProfileStraight = ["Straight", "Прямой"],
    ProfileBent = ["Bent", "Гнутый"],
    ProfileLengthX = ["Length X", "Длина X"],
    ProfileLengthY = ["Length Y", "Длина Y"],
    ProfileMirrorX = ["Mirror X", "Симметрия по X"],
    ProfileMirrorY = ["Mirror Y", "Симметрия по Y"],
    ProfileSectionTurn = ["Turn", "Угол поворота"],
    ProfileOffsetX = ["Offset X", "Сдвиг X"],
    ProfileOffsetY = ["Offset Y", "Сдвиг Y"],
    ProfileStart = ["Start", "Начало"],
    ProfileEnd = ["End", "Конец"],
    ProfileTrim = ["Trim", "Обрезка"],
    ProfileCutNone = ["No cut", "Без подрезки"],
    ProfileCutWidth = ["Width cut", "Срез по ширине"],
    ProfileCutHeight = ["Height cut", "Срез по высоте"],
    ProfileCutAngle = ["Cut angle", "Угол среза"],
    ProfileCutType = ["Cut", "Срез"],
    ProfileContour = ["Contour", "Контур"],
    ProfileContourSearch = ["Search contours", "Поиск контуров"],
    ProfileContourScene = ["Scene contours", "Контуры сцены"],
    ProfileContourCatalogue = ["Catalogue profiles", "Профили каталога"],
    ProfileContourNone = ["No closed contour or profile record found", "Замкнутых контуров и профилей каталога нет"],

    // ── Panel card ──────────────────────────────────────────────────────────
    PanelEditingInViewport = [
        "Editing in the viewport. Apply or cancel in the viewport toolbar.",
        "Редактирование в области просмотра. Примените или отмените на панели инструментов области просмотра."
    ],
    PanelFinishContour = [
        "Finish the current contour edit in the viewport first.",
        "Сначала завершите текущее редактирование контура в области просмотра."
    ],
    PanelSelectSingle = [
        "Select only this panel to edit its contour.",
        "Выберите только эту панель, чтобы редактировать её контур."
    ],
    PanelEditContour = ["Edit contour", "Редактировать контур"],
    CornerNone = ["None", "Нет"],
    CornerRadius = ["Radius", "Радиус"],
    CornerChamfer = ["Chamfer", "Фаска"],
    CornerNoneHint = ["The corner stays square.", "Угол остаётся прямым."],
    CornerHoverRadius = ["Radius {}", "Радиус {}"],
    CornerHoverChamfer = ["in {}, out {}", "внутрь {}, наружу {}"],
    SectionDimensions = ["Dimensions", "Размеры"],
    SectionNominalSize = ["Nominal size", "Номинальный размер"],
    PanelContourSetsSize = [
        "The contour ring sets the length and width.",
        "Длину и ширину задаёт контурное кольцо."
    ],
    PanelClassLengthOnly = [
        "The class fixes the width: this object resizes by length only.",
        "Класс фиксирует ширину: этот объект меняется только по длине."
    ],
    PanelClassSizeFixed = [
        "The class fixes the size: this object is not resized.",
        "Класс фиксирует размер: этот объект не изменяется."
    ],
    Length = ["Length", "Длина"],
    Width = ["Width", "Ширина"],
    LengthField = ["Length: {}", "Длина: {}"],
    WidthField = ["Width: {}", "Ширина: {}"],
    SectionMaterial = ["Material", "Материал"],
    PanelBoardByThickness = ["Plain {} mm board", "Плита {} мм"],
    PanelThicknessClearsMaterial = [
        "Writing a thickness or name here clears the catalogue material link.",
        "Запись толщины или названия здесь снимает ссылку на материал каталога."
    ],
    TemporaryBanding = ["Temporary {} × {} mm edge band", "Временная кромка {} × {} мм"],
    MaterialPickerTitle = ["Choose material", "Выбрать материал"],
    MaterialPickerSearch = ["Search materials", "Поиск материалов"],
    MaterialPickerAll = ["All materials", "Все материалы"],
    MaterialPickerNoMatch = ["No material matches.", "Подходящих материалов нет."],
    MaterialPickerKind = ["Kind", "Вид"],
    MaterialPickerSheet = ["Sheet", "Лист"],
    MaterialPickerSheetSize = ["{} × {}", "{} × {}"],
    MaterialPickerBuiltIn = ["Plain board", "Плита без записи"],
    MaterialPickerNoBoards = ["The catalogue holds no board for a panel.", "В каталоге нет плиты для панели."],
    MaterialPickerPreview = ["Preview", "Предпросмотр"],
    MaterialPickerGroup = ["Stock group", "Группа закупки"],
    MaterialFilterAny = ["Any", "Любая"],
    MaterialFilterRange = ["–", "–"],
    MaterialFilterMillimetres = ["mm", "мм"],
    MaterialFilterSheetLength = ["Sheet length ≥", "Длина листа ≥"],
    MaterialFilterSheetWidth = ["Sheet width ≥", "Ширина листа ≥"],
    MaterialFilterColourHint = ["white, oak", "белый, дуб"],
    MaterialFilterGroup = ["Stock group", "Группа закупки"],
    MaterialFilterGroupHint = ["e.g. hdf", "напр. hdf"],
    MaterialFilterBoards = ["Boards", "Плиты"],
    MaterialFilterAll = ["All boards", "Все плиты"],
    MaterialFilterCatalogue = ["Catalogue", "Каталог"],
    MaterialFilterPlain = ["Plain boards", "Плиты без записи"],
    MaterialFilterClear = ["Clear", "Сбросить"],
    PickerRecordId = ["Record", "Запись"],
    BandingPickerTitle = ["Choose edge banding", "Выбрать кромку"],
    BandingPickerFor = ["Choose edge banding for {}", "Выбрать кромку для {}"],
    BandingPickerSearch = ["Search edge banding", "Поиск кромок"],
    BandingPickerAll = ["All edge banding", "Все кромки"],
    BandingPickerNoMatch = ["No edge banding matches.", "Подходящих кромок нет."],
    BandingPickerPreview = ["Preview", "Предпросмотр"],
    BandingPickerTemporary = ["Temporary banding", "Временная кромка"],
    BandingPickerCount = ["{} edge bands", "{} кромок"],
    BandingPickerCountOne = ["{} edge band", "{} кромка"],
    BandingPickerChoose = ["Choose banding material", "Выбрать материал кромки"],
    BandingPickerNeedsMaterial = [
        "Choose a banding material first.",
        "Сначала выберите материал кромки."
    ],
    BandingPickerSize = ["{} × {} mm", "{} × {} мм"],
    ToolPickerTitle = ["Choose tool", "Выбрать фрезу"],
    ToolPickerFor = ["Choose tool for {}", "Выбрать фрезу для {}"],
    ToolPickerSearch = ["Search tools", "Поиск фрез"],
    ToolPickerAll = ["All tools", "Все фрезы"],
    ToolPickerNoMatch = ["No tool matches.", "Подходящих фрез нет."],
    ToolPickerPreview = ["Preview", "Предпросмотр"],
    ToolPickerCount = ["{} tools", "{} фрез"],
    ToolPickerCountOne = ["{} tool", "{} фреза"],
    FastenerPickerTitle = ["Choose fastener", "Выбрать крепёж"],
    FastenerPickerFor = ["Choose fastener for {}", "Выбрать крепёж для {}"],
    FastenerPickerSearch = ["Search fasteners", "Поиск крепежа"],
    FastenerPickerAll = ["All fasteners", "Все крепёж"],
    FastenerPickerNoMatch = ["No fastener matches.", "Подходящего крепежа нет."],
    FastenerPickerPreview = ["Preview", "Предпросмотр"],
    FastenerPickerCount = ["{} fasteners", "{} крепёж"],
    FastenerPickerCountOne = ["{} fastener", "{} крепёж"],
    PickerChoose = ["Choose", "Выбрать"],
    PickerModel = ["Model", "Модель"],
    MaterialsSceneFilter = ["Scene materials", "Материалы сцены"],
    MaterialsSceneFilterHint = [
        "Show only materials used in the active scene",
        "Показать только материалы, используемые в активной сцене"
    ],
    MaterialsSceneEmpty = ["This scene uses no material yet.", "В этой сцене пока нет материалов."],
    MaterialsSceneNoMatch = [
        "No scene material matches.",
        "Среди материалов сцены нет подходящих."
    ],
    SectionSurface = ["Surface", "Поверхность"],
    SectionDecorMapping = ["Picture placement", "Раскладка рисунка"],
    DecorFromRecord = ["The material record's numbers", "Числа из записи материала"],
    DecorQuarterTurn = ["Quarter turn", "Поворот на 90°"],
    DecorQuarterTurnHint = [
        "Adds a quarter turn to the picture the material record places",
        "Добавляет 90° к повороту рисунка из записи материала"
    ],
    DecorClearHint = [
        "Return to the material record's tile, offset and turn",
        "Вернуть ширину плитки, смещение и поворот из записи материала"
    ],
    PanelTextureDirection = ["Texture direction", "Направление текстуры"],
    PanelDirectionDefault = ["Default", "По умолчанию"],
    PanelDirectionAlongLength = ["Along length", "Вдоль длины"],
    PanelDirectionAlongWidth = ["Along width", "Вдоль ширины"],
    PanelDirectionAngle = ["Angle", "По углу"],
    PanelDirectionAngleHint = ["Measured anticlockwise from the length, 0° up to, not including, 360°", "Отсчитывается против часовой стрелки от длины, от 0° до 360°, не включая 360°"],
    SectionShape = ["Shape", "Форма"],
    SectionBanding = ["Banding", "Кромка"],
    PanelClassNoBanding = ["The class does not allow edge banding.", "Класс не допускает кромление."],
    PanelClassNoContour = ["The class does not allow outline edits.", "Класс не допускает редактирование контура."],
    SectionMachining = ["Machining", "Обработка"],
    SectionDiagnostics = ["Diagnostics", "Диагностика"],
    PanelMaterialMissingCatalogue = [
        "Panel material {} is missing from the catalogue.",
        "Материал панели {} отсутствует в каталоге."
    ],
    MissingMaterial = ["Missing material {}", "Материал {} отсутствует"],
    MaterialSlotMissing = [
        "The library has no material {}; choose another one.",
        "В библиотеке нет материала {}; выберите другой."
    ],
    NoMaterial = ["No material", "Нет материала"],
    SectionOutline = ["Outline", "Контур"],
    SectionFootprint = ["Base outline", "Контур основания"],
    ProductFrameNeedsHeight = ["A frame's outline is finished by its height pull.", "Контур каркаса завершается вытягиванием высоты."],
    ProductContourDraw = ["Draw the {} base outline on the plane, then pull its height.", "Нарисуйте контур основания {} на плоскости, затем вытяните высоту."],
    PanelContourRingOne = ["Contour ring · {} segment", "Контурное кольцо · {} сегмент"],
    PanelContourRingFew = ["Contour ring · {} segments", "Контурное кольцо · {} сегмента"],
    PanelContourRingMany = ["Contour ring · {} segments", "Контурное кольцо · {} сегментов"],
    ArcsCount = ["Arcs {}", "Дуги: {}"],
    BakeOutlineHint = [
        "Bakes the outline into a ring. Corners, chamfers and bows become segments; undo restores them.",
        "Преобразует контур в кольцо. Углы, фаски и прогибы становятся сегментами; отмена вернёт их."
    ],
    ContourReshapeHint = [
        "Reshapes the ring in the viewport. Undo restores it.",
        "Изменяет кольцо в области просмотра. Отмена вернёт прежнее."
    ],
    SectionBowedEdges = ["End bows", "Прогибы торцов"],
    SectionBevels = ["End bevels", "Скосы торцов"],
    SectionBend = ["Bend", "Изгиб"],
    BentSizeHint = ["The developed size follows the bend form", "Габариты следуют форме гиба"],
    BentPointsHint = [
        "Click the start corner, the height point, the far end and the bulge",
        "Укажите начало, точку высоты, дальний торец и точку прогиба"
    ],
    BendFlat = ["Flat", "Плоская"],
    BendWall = ["Bent wall", "Гнутая стенка"],
    BendArc = ["Wall arc", "Стенка-дуга"],
    BendStart = ["First straight run", "Первый прямой участок"],
    BendAngle = ["Turn angle", "Угол поворота"],
    BendRadius = ["Bend radius", "Радиус гиба"],
    BendSagitta = ["Sagitta", "Стрела прогиба"],
    BendFlatHint = [
        "Choose Bent wall or Wall arc to bend the finished board.",
        "Выберите «Гнутая стенка» или «Стенка-дуга», чтобы согнуть готовую панель."
    ],
    ToolBentPanel = ["Bent panel", "Гнутая панель"],
    BentForm = ["Form", "Форма"],
    BentLegA = ["Leg L1", "Участок L1"],
    BentLegB = ["Leg L2", "Участок L2"],
    BentWidth = ["Width W", "Ширина W"],
    BentSymmetric = ["Symmetric", "Симметрия"],
    BentAxis = ["Bend axis", "Ось гиба"],
    BentAxisX = ["Along X", "Вдоль OX"],
    BentAxisY = ["Along Y", "Вдоль OY"],
    BentConcave = ["Concave", "Вогнутая"],
    BentChord = ["Chord C", "Хорда C"],
    BentShift = ["Shift T", "Сдвиг T"],
    BentCreateHint = [
        "Creates a bent panel of K3's two forms in the open product; edit its form on the card.",
        "Создаёт гнутую панель одной из двух форм К3 в открытом изделии; форму правьте в карточке."
    ],
    SectionProfiles = ["End profiles", "Профили торцов"],
    PanelSummaryTitle = ["Summary", "Сводка"],
    PanelSummarySize = ["Size", "Размер"],
    PanelSummarySizeValue = ["{} × {} mm", "{} × {} мм"],
    PanelSummaryTreatments = ["Treatments", "Обработки"],
    PanelSummaryProfiles = ["Profiles: {}", "Профили: {}"],
    PanelSummaryBevels = ["Bevels: {}", "Фаски: {}"],
    PanelSummaryBows = ["Bows: {}", "Прогибы: {}"],
    PanelSummaryCorners = ["Corners: {}", "Углы: {}"],
    PanelSummaryTrims = ["End trims: {}", "Подрезки торцов: {}"],
    PanelCountProfileOne = ["{} profile", "{} профиль"],
    PanelCountProfileFew = ["{} profiles", "{} профиля"],
    PanelCountProfileMany = ["{} profiles", "{} профилей"],
    PanelCountBandingOne = ["{} banding", "{} кромка"],
    PanelCountBandingFew = ["{} bandings", "{} кромки"],
    PanelCountBandingMany = ["{} bandings", "{} кромок"],
    PanelCountOperationOne = ["{} operation", "{} операция"],
    PanelCountOperationFew = ["{} operations", "{} операции"],
    PanelCountOperationMany = ["{} operations", "{} операций"],
    PanelCountFastenerOne = ["{} fastener", "{} крепёж"],
    PanelCountFastenerFew = ["{} fasteners", "{} крепежа"],
    PanelCountFastenerMany = ["{} fasteners", "{} крепежей"],
    OpenBanding = ["Open Banding", "Открыть кромку"],
    OpenBandingHint = ["Show the panel's edge banding", "Показать кромление панели"],
    OpenShape = ["Open Shape", "Открыть форму"],
    OpenShapeHint = ["Show the panel's profiles and bevels", "Показать профили и фаски панели"],
    BandingBlockedByBevel = ["Blocked by an end bevel", "Мешает скос торца"],
    BandingBlockedByProfile = ["Blocked by an end profile", "Мешает профиль торца"],
    BandingTrimmedByProfile = ["Trimmed by the whole-contour profile", "Срезается профилем всего контура"],
    ProfileTopRadius = ["Top radius", "Верхний радиус"],
    ProfileBottomRadius = ["Bottom radius", "Нижний радиус"],
    ProfileNone = ["None", "Нет"],
    ProfileWith = ["Profile · {}", "Профиль · {}"],
    ProfileCutout = ["Cutout {}", "Вырез {}"],
    ProfileRadiiSummary = ["Top {} mm · bottom {} mm", "Верх {} мм · низ {} мм"],
    ProfileShift = ["Shift", "Сдвиг"],
    ProfileShiftFaceA = ["Face A (top radius only)", "Грань A (только верхний радиус)"],
    ProfileShiftFaceB = ["Face B (bottom radius only)", "Грань B (только нижний радиус)"],
    ProfileOffset = ["Offset", "Смещение"],
    ProfileLength = ["Length", "Длина"],
    ProfileFinish = ["Section", "Секция"],
    ProfileWholeContour = ["Whole contour", "Весь контур"],
    ProfileBandTrimmed = [
        "The profile trims the edge band on this edge.",
        "Профиль срежет кромку на этом торце."
    ],
    ProfileWholeContourBandTrimmed = [
        "The whole-contour profile trims every edge band.",
        "Профиль всего контура срежет все кромки."
    ],
    ProfileClearBand = ["Clear band", "Убрать кромку"],
    ProfileConflictBevel = [
        "This edge has a bevel; clear the bevel first.",
        "На этом торце есть фаска; сначала снимите фаску."
    ],
    ProfileConflictWholeContourBevel = [
        "A bevel conflicts with the whole-contour profile; clear the bevel first.",
        "Фаска мешает профилю всего контура; сначала снимите фаску."
    ],
    ProfileConflictWholeContourOverlap = [
        "An edge profile already covers this contour; clear it first.",
        "Профиль торца уже задан на контуре; сначала снимите его."
    ],
    ProfileConflictEdgeUnderWholeContour = [
        "A whole-contour profile already covers this edge; clear it first.",
        "Весь контур уже профилирован; сначала снимите профиль контура."
    ],
    ProfileLimitReached = [
        "The panel already carries the most end profiles; clear one first.",
        "У панели уже максимальное число профилей торцов; сначала снимите один."
    ],
    ProfileClearBevel = ["Clear bevel", "Убрать фаску"],
    ProfileRadiiTooLarge = [
        "The radii together exceed the {} mm thickness.",
        "Сумма радиусов больше толщины {} мм."
    ],
    ProfileCutoutUnsupported = [
        "End profiles on cutout contours are not supported yet; clear the cutout profile first.",
        "Профили торцов на контурах вырезов пока не поддерживаются; сначала снимите профиль выреза."
    ],
    ProfileRadiusLimit = [
        "Each radius up to {} mm (panel thickness).",
        "Каждый радиус до {} мм (толщина панели)."
    ],
    CornerRadiusLimit = [
        "Maximum radius {} mm on the adjacent sides.",
        "Максимальный радиус {} мм по смежным сторонам."
    ],
    CornerRadiusTooLarge = [
        "The radius exceeds the {} mm available on the adjacent sides.",
        "Радиус больше {} мм, оставшихся на смежных сторонах."
    ],
    CornerChamferLimit = [
        "Maximum in {} mm, out {} mm on the adjacent sides.",
        "Максимум внутрь {} мм, наружу {} мм по смежным сторонам."
    ],
    CornerChamferTooLarge = [
        "The setbacks exceed the sides available (in {} mm, out {} mm).",
        "Свесы больше доступного на сторонах (внутрь {} мм, наружу {} мм)."
    ],
    CornerWith = ["Corner {}", "Угол {}"],
    Inward = ["in", "внутрь"],
    Outward = ["out", "наружу"],
    Clear = ["Clear", "Очистить"],
    AddEdgeMaterial = [
        "Add an edge material to the catalogue first.",
        "Сначала добавьте материал кромки в каталог."
    ],
    AddBanding = ["Add banding", "Добавить кромку"],
    ChooseSegment = ["Choose a segment", "Выберите сегмент"],
    MachiningIssueOne = ["1 machining issue is shown with its operation.", "1 замечание по обработке показано у операции."],
    MachiningIssueFew = ["{} machining issues are shown with their operations.", "{} замечания по обработке показаны у операций."],
    MachiningIssueMany = ["{} machining issues are shown with their operations.", "{} замечаний по обработке показаны у операций."],
    NoIssues = ["No issues.", "Замечаний нет."],
    GeometryError = ["Geometry: {}", "Геометрия: {}"],
    EdgeBottom = ["Bottom", "Нижняя"],
    EdgeRight = ["Right", "Правая"],
    EdgeTop = ["Top", "Верхняя"],
    EdgeLeft = ["Left", "Левая"],
    EdgeGeneric = ["Edge", "Кромка"],
    EdgeWith = ["Edge {}", "Кромка {}"],
    DiagPanelMaterialMissing = [
        "Panel material {} is missing from the catalogue.",
        "Материал панели {} отсутствует в каталоге."
    ],
    DiagEdgeMaterialMissing = [
        "The {} end uses missing edge material {}.",
        "Торец «{}» использует отсутствующий материал кромки {}."
    ],
    DiagCornerMaterialMissing = [
        "Corner {} uses missing edge material {}.",
        "Угол {} использует отсутствующий материал {}."
    ],
    DiagSegmentMaterialMissing = [
        "Segment {} uses missing edge material {}.",
        "Сегмент {} использует отсутствующий материал {}."
    ],
    DiagNonPositiveCore = ["The panel core is not positive.", "Сердцевина панели не положительна."],
    DiagInvalidOutline = [
        "The panel outline or its edge banding does not form a valid contour.",
        "Контур панели или его кромка не образуют допустимый контур."
    ],
    DiagMachiningOutsideCore = ["Machining {} lies outside the core.", "Обработка {} выходит за сердцевину."],
    DiagCoreRemoved = ["The cutouts remove the whole panel core.", "Вырезы удаляют всю сердцевину панели."],
    DiagCoreDisconnected = [
        "The cutouts split the panel core into disconnected pieces.",
        "Вырезы разделяют сердцевину панели на несвязанные части."
    ],
    DiagBlindDepth = [
        "Machining {} blind depth {} is not less than thickness {}.",
        "Глубина {} обработки {} не меньше толщины {}."
    ],
    DiagMillingMissesOutline = [
        "Machining {} runs {} inside the outline, further than the cutter reaches ({}), so the band outside it would come free.",
        "Обработка {} идёт на {} внутрь контура, дальше вылета фрезы ({}), поэтому наружная полоса отделится."
    ],
    DiagProfileNotBuildable = [
        "The panel's end profile cannot be built; check its radii, shift and target.",
        "Профиль торца панели не может быть построен; проверьте радиусы, сдвиг и цель."
    ],
    DiagCutterMissing = [
        "Machining {} names cutter {}, which the catalogue no longer carries; the {} offset it was to run at is not cut.",
        "В обработке {} указана фреза {}, которой нет в каталоге; смещение {} не фрезеруется."
    ],
    SegmentWithArc = ["Segment {} (arc)", "Сегмент {} (дуга)"],
    SegmentWith = ["Segment {}", "Сегмент {}"],

    // ── The inspector's findings ────────────────────────────────────────────
    FindingEnvelopeOut = [
        "{} leaves the product envelope by {} mm on {}.",
        "{} выходит за габарит изделия на {} мм по {}."
    ],
    FindingBodyOverlap = [
        "{} and {} share volume.",
        "{} и {} занимают один объём."
    ],
    FindingHardwareInsidePanel = [
        "{} passes through {} outside any cutout, groove, milling or bore the panel declares.",
        "{} проходит сквозь {} вне выреза, паза, фрезеровки или отверстия, объявленных панелью."
    ],
    FindingHardwareOverlap = [
        "{} and {} share volume.",
        "{} и {} занимают один объём."
    ],
    FindingApproximateOverlap = [
        "{} and {} overlap within a coarse box reading (geometry was not resolved exactly).",
        "{} и {} пересекаются по грубой оценке коробками (геометрия не разрешена точно)."
    ],
    FindingShelfWide = [
        "{} is {} mm wider than its {} mm opening.",
        "{} шире своего проёма на {} мм (проём {} мм)."
    ],
    FindingShelfLoose = [
        "{} is {} mm narrower than its {} mm opening allows and sits loose.",
        "{} уже своего проёма на {} мм и сидит свободно (проём {} мм)."
    ],
    FindingRailOutside = [
        "{} stands outside its compartment or the product envelope.",
        "{} стоит вне своей секции или габарита изделия."
    ],
    FindingRailDrop = [
        "{} hangs {} mm below the top, not the {} mm the workshop uses.",
        "{} висит на {} мм ниже верха, а мастерская вешает на {} мм."
    ],
    FindingRailClearance = [
        "{} is {} mm from a shelf; the workshop keeps {} mm.",
        "От {} до полки {} мм; мастерская держит {} мм."
    ],
    FindingEdgeMissing = [
        "{} has no banding on the visible edge {}.",
        "У {} не окромлён видимый торец {}."
    ],
    FindingEdgeHidden = [
        "{} carries banding on the hidden edge {}.",
        "У {} окромлён скрытый торец {}."
    ],
    FindingDoorGap = [
        "The gap between {} and {} is {} mm, not {} mm.",
        "Зазор между {} и {} — {} мм, а не {} мм."
    ],
    FindingDoorSize = [
        "{} is {} mm wide; its opening wants {} mm.",
        "Ширина {} — {} мм, а проём требует {} мм."
    ],
    FindingDoorOverlap = [
        "{} and {} overlap by volume.",
        "{} и {} пересекаются по объёму."
    ],
    FindingFastenBore = [
        "{} is Ø{} mm; {} is {} mm thick and the workshop leaves {} mm of wall beside a bore, so this one needs {} mm.",
        "{} — Ø{} мм; {} толщиной {} мм, а мастерская оставляет {} мм стенки рядом со сверловкой, то есть нужно {} мм."
    ],
    FindingFastenLength = [
        "{} is {} mm long, and {} with {} mm of the panel behind it gives a {} mm stack for it to reach into {} mm.",
        "{} длиной {} мм, а {} с заглублением {} мм в ответную панель даёт стопу {} мм, куда он входит на {} мм."
    ],
    FindingConnectionLost = [
        "Joint {} names panel {}, which the document no longer holds. The joint is kept: put the panel back or remove the joint.",
        "Соединение {} называет панель {}, которой в документе больше нет. Соединение сохранено: верните панель или удалите соединение."
    ],
    FindingConnectionStack = [
        "Joints {} and {} both drill the end of {}: their fasteners land where the other's are.",
        "Соединения {} и {} сверлят торец {}: их крепёж попадает на место другого."
    ],
    FindingConnectionPatch = [
        "Joint {} measures the contact patch and {} touches nothing along that end, so the run places no fasteners.",
        "Соединение {} учитывает пятно контакта, а {} не касается его по этому торцу, поэтому крепёж не ставится."
    ],
    FindingImportLeftover = [
        "The scene carries {} import leftovers: closed paths {}, meshes under 5 mm {}, flat fragments {}, degenerate extrusions {} and empty containers {}.",
        "В сцене {} объектов импорта: замкнутых контуров {}, сеток меньше 5 мм {}, плоских фрагментов {}, вырожденных выдавливаний {} и пустых контейнеров {}."
    ],
    FindingCoplanarFaces = [
        "{} and {} share a face plane at {} = {} mm and their faces overlap by {} mm².",
        "{} и {} лежат в одной плоскости граней {} = {} мм, а их грани перекрываются на {} мм²."
    ],
    FindingSheet = [
        "{} is {} x {} mm and does not fit the {} x {} mm sheet.",
        "{} — {} x {} мм и не помещается на лист {} x {} мм."
    ],
    CornerGeneric = ["Corner", "Угол"],
    CornerRadiusSuffix = [" (radius)", " (радиус)"],
    CornerChamferSuffix = [" (chamfer)", " (фаска)"],
    CornerWithShape = ["{}{}", "{}{}"],
    Included = ["Included", "Включено"],
    RemoveBanding = ["Remove banding", "Убрать кромку"],

    // ── Camera and light cards ──────────────────────────────────────────────
    SectionProjection = ["Projection", "Проекция"],
    Perspective = ["Perspective", "Перспективная"],
    Orthographic = ["Orthographic", "Ортогональная"],
    FieldOfView = ["Field of view", "Поле зрения"],
    BetweenRange = ["Between {} and {}.", "От {} до {}."],
    CameraHeightHint = ["2000 mm", "2000 мм"],
    PositiveAtMost = ["Positive and at most {}.", "Положительное и не больше {}."],
    SectionRenderView = ["Render view", "Вид рендера"],
    RenderFromCamera = ["Render the scene from this camera", "Рендерить сцену с этой камеры"],
    ViewCameraLookFrom = ["Look from this camera", "Смотреть из этой камеры"],
    ViewCameraFree = ["Free view", "Свободный вид"],
    ViewCameraPin = ["Pin view", "Закрепить вид"],
    ViewCameraPinHint = ["Navigation keeps this camera in the view", "Навигация не покидает эту камеру"],
    ViewCameraBadge = ["Camera: {}", "Камера: {}"],
    ViewCameraPicker = ["View camera", "Камера вида"],
    FieldOfViewError = ["Field of view: {}.", "Поле зрения: {}."],
    FovMustBeBetween = ["Field of view must be between {} and {}.", "Поле зрения должно быть от {} до {}."],
    OrthoHeightError = ["Orthographic height: {}.", "Ортогональная высота: {}."],
    OrthoHeightPositiveAtMost = [
        "Orthographic height must be positive and at most {}.",
        "Ортогональная высота должна быть положительной и не больше {}."
    ],
    SectionLight = ["Light", "Свет"],
    SectionLightEmission = ["Emission", "Излучение"],
    Sun = ["Sun", "Солнце"],
    Point = ["Point", "Точечный"],
    Area = ["Window", "Окно"],
    Spot = ["Spot", "Прожектор"],
    LightSize = ["Face", "Плоскость"],
    LightSizeRange = [
        "A light's face must be between {} and {} mm a side.",
        "Плоскость источника должна быть от {} до {} мм по стороне."
    ],
    Colour = ["Colour", "Цвет"],
    PowerWatts = ["Power (W)", "Мощность (Вт)"],
    LightStrength = ["Strength (W/m²)", "Яркость (Вт/м²)"],
    Intensity = ["Intensity", "Интенсивность"],
    Power = ["Power", "Мощность"],
    UseTemperature = ["Colour temperature", "Цветовая температура"],
    Temperature = ["Temperature (K)", "Температура (K)"],
    ExposureStops = ["Exposure (st)", "Экспозиция (ст)"],
    CastShadow = ["Cast shadows", "Отбрасывает тени"],
    DiffuseFactor = ["Diffuse factor", "Множитель диффузии"],
    SpecularFactor = ["Specular factor", "Множитель бликов"],
    VolumeFactor = ["Volume factor", "Множитель объёма"],
    VolumeScatter = ["Volume scatter", "Лучи в пыли"],
    VolumeScatterHint = [
        "Whether this light scatters in dust; off keeps its light on surfaces",
        "Рассеивает ли свет в пыли; выкл. сохраняет освещение поверхностей"
    ],
    SunAngle = ["Sun angle (°)", "Угол солнца (°)"],
    LampRadius = ["Radius (mm)", "Радиус (мм)"],
    SpotSize = ["Cone angle (°)", "Угол конуса (°)"],
    SpotBlend = ["Cone blend", "Сглаживание конуса"],
    AreaShape = ["Face shape", "Форма плоскости"],
    AreaShapeSquare = ["Square", "Квадрат"],
    AreaShapeRectangle = ["Rectangle", "Прямоугольник"],
    AreaShapeDisk = ["Disk", "Диск"],
    AreaShapeEllipse = ["Ellipse", "Эллипс"],
    AreaSpread = ["Spread (°)", "Рассеяние (°)"],
    AreaNormalize = ["Normalize power", "Нормировать мощность"],
    AreaPortal = ["Is portal", "Это портал"],
    LightRange = ["{} must be between {} and {}.", "{}: допустимо от {} до {}."],
    ColourComponents = ["Colour components must be between 0 and 1.", "Компоненты цвета должны быть от 0 до 1."],
    IntensityRange = ["{} must be between 0 and {}.", "{}: допустимо от 0 до {}."],


    // ── Semantic classes (ADR 0094) ──────────────────────────────────────────
    ClassFamilySeating = ["Seating", "Места для сидения"],
    ClassFamilyInterior = ["Interior", "Интерьер"],
    ClassFamilyLying = ["Lying", "Места для лежания"],
    ClassFamilyCase = ["Case", "Корпус"],
    ClassFamilySurfaces = ["Surfaces", "Поверхности"],
    ClassFamilyFittings = ["Fittings", "Фурнитура"],
    ClassFamilyAppliances = ["Appliances", "Бытовая техника"],
    ClassFamilyBoardsTrim = ["Boards and trim", "Плиты и погонаж"],
    ClassFamilyGeneral = ["General", "Общее"],

    ClassChair = ["Chair", "Стул"],
    ClassStool = ["Stool", "Табурет"],
    ClassBench = ["Bench", "Скамья"],
    ClassSofa = ["Sofa", "Диван"],
    ClassBed = ["Bed", "Кровать"],
    ClassMattress = ["Mattress", "Матрас"],
    ClassCabinet = ["Cabinet", "Шкаф корпусный"],
    ClassBaseCabinet = ["Base cabinet", "Шкаф нижний"],
    ClassWallCabinet = ["Wall cabinet", "Шкаф навесной"],
    ClassTallCabinet = ["Tall cabinet", "Шкаф высокий"],
    ClassVerticalPanel = ["Upright", "Стойка"],
    ClassHorizontalPanel = ["Horizontal", "Горизонт"],
    ClassBackPanel = ["Back", "Стенка"],
    ClassDrawerBoxPart = ["Drawer box part", "Деталь ящика"],
    ClassGlassShelf = ["Glass shelf", "Стеклянная полка"],
    ClassTamburatPanel = ["Tamburat panel", "Плита тамбурат"],
    ClassBentPanel = ["Bent panel", "Гнутая панель"],
    ClassHingedDoorMade = ["Hinged door, made", "Дверь распашная, своя"],
    ClassHingedDoorBought = ["Hinged door, bought", "Дверь распашная, покупная"],
    ClassSlidingDoorMade = ["Sliding door, made", "Дверь раздвижная, своя"],
    ClassSlidingDoorBought = ["Sliding door, bought", "Дверь раздвижная, покупная"],
    ClassLiftUpMade = ["Lift-up front, made", "Откидной фасад, свой"],
    ClassLiftUpBought = ["Lift-up front, bought", "Откидной фасад, покупной"],
    ClassDrawerFrontMade = ["Drawer front, made", "Фасад ящика, свой"],
    ClassDrawerFrontBought = ["Drawer front, bought", "Фасад ящика, покупной"],
    ClassDrawerMade = ["Drawer, made", "Ящик, свой"],
    ClassDrawerBought = ["Drawer, bought", "Ящик, покупной"],
    ClassTable = ["Table", "Стол"],
    ClassFloorTable = ["Floor table", "Стол напольный"],
    ClassWallTable = ["Wall table", "Стол навесной"],
    ClassCardHinge = ["Card hinge", "Петля карточная"],
    ClassCardHingeOverlay = ["Card hinge, overlay", "накладная"],
    ClassCardHingeInset = ["Card hinge, inset", "вкладная"],
    ClassCardHingeHalf = ["Card hinge, half-overlay", "полунакладная"],
    ClassCupHinge = ["Cup hinge", "Петля чашечная"],
    ClassCupHingeOverlay = ["Cup hinge, overlay", "накладная"],
    ClassCupHingeInset = ["Cup hinge, inset", "вкладная"],
    ClassCupHingeHalf = ["Cup hinge, half-overlay", "полунакладная"],
    ClassRunner = ["Runner", "Направляющая"],
    ClassRunnerRoller = ["Roller runner", "роликовая"],
    ClassRunnerBall = ["Ball-bearing runner", "шариковая"],
    ClassRunnerUndermount = ["Undermount runner", "скрытая"],
    ClassHandle = ["Handle", "Ручка"],
    ClassCamConnector = ["Cam connector", "Эксцентрик"],
    ClassShelfPin = ["Shelf pin", "Полкодержатель"],
    ClassLiftMechanism = ["Lift mechanism", "Подъёмный механизм"],
    ClassLock = ["Lock", "Замок"],
    ClassLightProfile = ["Light profile", "Профиль подсветки"],
    ClassAccessory = ["Accessory", "Аксессуар"],
    ClassSupport = ["Support", "Опора"],
    ClassInsetFoot = ["Inset foot", "Подпятник"],
    ClassSlidingSystem = ["Sliding door system", "Система раздвижных дверей"],
    ClassFastener = ["Fastener", "Крепёж"],
    ClassSink = ["Sink", "Мойка"],
    ClassHob = ["Hob", "Варочная панель"],
    ClassOven = ["Oven", "Духовой шкаф"],
    ClassExtractor = ["Extractor", "Вытяжка"],
    ClassDishwasher = ["Dishwasher", "Посудомоечная машина"],
    ClassRefrigerator = ["Refrigerator", "Холодильник"],
    ClassWasher = ["Washer", "Стиральная машина"],
    ClassWorktop = ["Worktop", "Столешница"],
    ClassPlinth = ["Plinth", "Цоколь"],
    ClassCornice = ["Cornice", "Карниз"],
    ClassWallPanel = ["Wall panel", "Стеновая панель"],
    ClassEdgeProfile = ["Edge profile", "Кромочный профиль"],
    ClassSlidingDoorProfile = ["Sliding-door profile", "Профиль раздвижной двери"],
    ClassHangingRail = ["Hanging rail", "Штанга"],
    ClassFiller = ["Filler strip", "Добор"],
    ClassGeneralProduct = ["General product", "Изделие общего назначения"],
    ClassPendant = ["Pendant", "Подвес"],
    ClassFaucet = ["Faucet", "Смеситель"],
    ClassVase = ["Vase", "Ваза"],
    ClassPlant = ["Plant", "Растение"],
    ClassFruitBowl = ["Fruit bowl", "Фруктовница"],
    ClassBooks = ["Books", "Книги"],

    // ── Properties card ─────────────────────────────────────────────────────
    PropertiesTitle = ["Properties", "Свойства"],
    KeyHint = ["key", "ключ"],
    Add = ["Add", "Добавить"],
    Unclassified = ["unclassified", "без классификации"],
    PropertyKindText = ["Text", "Текст"],
    PropertyKindInteger = ["Integer", "Целое"],
    PropertyKindBool = ["Bool", "Логическое"],
    PropertyKindLength = ["Length", "Длина"],
    PropertyKindAngle = ["Angle", "Угол"],
    PropertyKindClass = ["Class", "Класс"],
    ClassPickerSearch = ["Search by name, code or alias", "Поиск по названию, коду или синониму"],
    ClassPickerNoMatch = ["No class matches.", "Нет подходящего класса."],
    ClassPickerNotInRegistry = ["not in the registry", "нет в реестре"],
    ClassPickerHint = ["Assign a class from the registry", "Назначить класс из реестра"],

    // ── Small shared strings ────────────────────────────────────────────────
    MeshVertexNoun = ["vertex", "вершина"],
    MeshFaceNoun = ["face", "грань"],
    UiScale = ["UI scale", "Масштаб интерфейса"],
    UiScaleHint = [
        "Icons are rasterised at the new pixel size instead of stretched",
        "Значки растрируются в новом размере пикселя, а не растягиваются"
    ],
    ExtrudeRefused = ["The selected drawing cannot be extruded: {}", "Выбранный контур нельзя выдавить: {}"],
    LockedNode = [
        "{} is locked. Unlock it in the scene tree to change it.",
        "{} заблокирован. Снимите блокировку в дереве сцены, чтобы изменить его."
    ],
    TheNode = ["The node", "Узел"],
    MenuLocked = [
        "The node is locked; unlock it before changing it",
        "Узел заблокирован: снимите блокировку, чтобы изменить его"
    ],

    // ── Scene tree ──────────────────────────────────────────────────────────
    TreeBadgeComponent = ["component", "компонент"],
    TreeBadgeCamera = ["camera", "камера"],
    TreeBadgeLight = ["light", "свет"],
    /// The row of a node that places a catalogue record (ADR 0149).
    TreeBadgeInstance = ["instance", "экземпляр"],
    /// The row of a drilling segment: a placed axis and the bores it drills (ADR 0272).
    TreeBadgeDrilling = ["drilling", "сверловка"],
    TreeBadgeMesh = ["mesh", "сетка"],
    TreeBadgeContour = ["contour", "контур"],
    TreeBadgePath = ["path", "путь"],
    TreeBadgeContours = ["contours", "контуры"],
    TreeBadgeProfile = ["profile", "профиль"],
    TreeBadgeSphere = ["sphere", "сфера"],
    TreeBadgeCone = ["cone", "конус"],
    TreeAddChild = ["Add child", "Добавить дочерний"],
    TreeAddChildHint = ["Create the next node inside this container", "Следующий созданный узел попадёт в этот контейнер"],
    TreeDropBefore = ["Move before {}", "Переместить перед {}"],
    TreeDropAfter = ["Move after {}", "Переместить после {}"],
    TreeDropInto = ["Move into {}", "Переместить внутрь {}"],
    TreeDropRoot = ["Move to the scene root", "Переместить в корень сцены"],
    TreeShow = ["Show", "Показать"],
    TreeHide = ["Hide", "Скрыть"],
    TreeUnlock = ["Unlock", "Снять блокировку"],
    TreeLock = ["Lock", "Заблокировать"],
    TreeIsolate = ["Isolate", "Изолировать"],
    TreeIsolateHint = ["Hide every other branch of the scene", "Скрыть все остальные ветви сцены"],
    TreeShowAll = ["Show all", "Показать всё"],
    TreeShowAllHint = ["Show every hidden node again", "Снова показать все скрытые узлы"],
    TreeShowAllNothing = ["Nothing is hidden", "Ничего не скрыто"],
    TreeOpenFrame = ["Open frame", "Открыть каркас"],
    TreeCloseFrame = ["Close frame", "Закрыть каркас"],
    TreeCloseGroup = ["Close group", "Закрыть группу"],
    MenuAddPanel = ["Add panel", "Добавить панель"],
    MenuAddAccessory = ["Add accessory", "Добавить аксессуар"],
    MenuParameters = ["Parameters", "Параметры"],
    TreeActiveProduct = ["Open for parts", "Открыто для деталей"],
    /// The tree's top-level groups: a maker looks for what an object *means*, not for the frame that
    /// holds it (U158).
    TreeGroupTop = ["Elements of the top", "Элементы верха"],
    TreeGroupBottom = ["Elements of the bottom", "Элементы низа"],
    TreeGroupLong = ["Long parts", "Длинномеры"],
    TreeGroupOther = ["Other", "Прочее"],
    TreeSearchHint = ["Search by name", "Поиск по имени"],
    FindInTree = ["Find in tree", "Найти в дереве"],
    FindInTreeHint = [
        "Clear the tree filter, open the ancestors and scroll to the selected node",
        "Сбросить фильтр дерева, раскрыть предков и прокрутить к выбранному узлу"
    ],
    TreeFilterAll = ["All", "Все"],
    TreeFilterKind = ["Kind", "Тип"],
    TreeFilterGeometry = ["Geometry", "Геометрия"],
    TreeFilterNoMaterial = ["No material", "Без материала"],
    TreeFilterHidden = ["Hidden", "Скрытые"],
    TreeFilterCount = ["{} of {} nodes", "{} из {} узлов"],
    TreeFilterPanel = ["Panel", "Панель"],
    TreeFilterContainer = ["Container", "Контейнер"],
    TreeFilterObject = ["Object", "Объект"],
    TreeFilterCamera = ["Camera", "Камера"],
    TreeFilterLight = ["Light", "Свет"],
    TreeFilterInstance = ["Instance", "Экземпляр"],
    TreeFilterDrilling = ["Drilling", "Сверловка"],
    TreeFilterPath = ["Path", "Путь"],
    TreeFilterAsset = ["Mesh", "Сетка"],
    TreeFilterFeature = ["Feature", "Контур"],
    TreeFilterPrimitive = ["Primitive", "Примитив"],
    TreeFilterProfile = ["Profile", "Профиль"],

    // ── Product card ────────────────────────────────────────────────────────
    ProductCardTitle = ["New product frame", "Новый каркас изделия"],
    Height = ["Height", "Высота"],
    MountFloor = ["On the floor", "На полу"],
    MountWall = ["On the wall", "На стене"],

    // ── Container card ──────────────────────────────────────────────────────
    ContainerRoleComponent = ["Component", "Компонент"],
    ContainerRoleGroup = ["Group", "Группа"],
    ContainerComponentDescription = [
        "A furniture or industrial component. It keeps its own identity and must be converted to a group before Ungroup will flatten it.",
        "Мебельный или промышленный компонент. Он сохраняет свою идентичность, и перед разгруппировкой его нужно преобразовать в группу."
    ],
    ContainerGroupDescription = [
        "An organisational container with no furniture type. Ungroup flattens it into its parent without moving any child in world space.",
        "Организационный контейнер без мебельного типа. Разгруппировка переносит его содержимое в родителя, не сдвигая дочерние узлы в мировом пространстве."
    ],
    SelectNodeInTree = ["Select a node in the scene tree.", "Выберите узел в дереве сцены."],
    SectionName = ["Name", "Имя"],
    NodeNameEmpty = ["A node needs a name.", "У узла должно быть имя."],
    SectionContainer = ["Container", "Контейнер"],
    RootDescription = [
        "Root; it defines the world frame and is never a furniture component.",
        "Корень; задаёт мировую систему координат и не является мебельным компонентом."
    ],
    ChildrenCount = ["Children  {}", "Дочерние узлы: {}"],
    InspectorEnterGroup = ["Enter group", "Войти в группу"],
    InspectorPanelIdentity = ["{} mm · {}", "{} мм · {}"],
    InspectorChildrenOne = ["{} child", "{} дочерний узел"],
    InspectorChildrenFew = ["{} children", "{} дочерних узла"],
    InspectorChildrenMany = ["{} children", "{} дочерних узлов"],
    InspectorChildrenList = ["{}: {}", "{}: {}"],
    InspectorNoChildren = ["No children", "Нет дочерних узлов"],
    InspectorCameraPerspective = ["Perspective, {}°", "Перспективная, {}°"],
    InspectorCameraOrthographic = ["Orthographic, {} mm", "Ортогональная, {} мм"],
    InspectorItemMissing = ["Catalogue item {}", "Запись каталога {}"],
    InspectorDrillingIdentity = ["Bores Ø{} mm", "Отверстия Ø{} мм"],
    SectionCreateInside = ["Create inside", "Создать внутри"],
    AddChildHint = ["The next created node lands in this container", "Следующий созданный узел попадёт в этот контейнер"],

    // ── Placement and pivot cards ───────────────────────────────────────────
    Origin = ["Origin", "Начало координат"],
    Transform = ["Transform", "Положение и поворот"],
    Location = ["Location", "Положение"],
    OriginOutOfRange = [
        "The stored origin is outside the editable millimetre range.",
        "Сохранённое начало выходит за редактируемый диапазон миллиметров."
    ],
    Rotation = ["Rotation", "Поворот"],
    Apply = ["Apply", "Применить"],
    NodeNotInScene = ["node {} is not in the scene", "узел {} отсутствует в сцене"],
    FieldWithError = ["{}: {}", "{}: {}"],
    RotateAxis = ["Rotate {}", "Поворот {}"],
    LengthErrorEmpty = ["enter a length in millimetres", "введите длину в миллиметрах"],
    LengthErrorInvalid = ["not a valid millimetre value", "недопустимое значение в миллиметрах"],
    LengthErrorTooPrecise = [
        "use at most three decimal places in millimetres",
        "не больше трёх знаков после запятой в миллиметрах"
    ],
    LengthErrorOutOfRange = ["length is outside the supported range", "длина выходит за поддерживаемый диапазон"],
    DegreesErrorEmpty = ["enter an angle in degrees", "введите угол в градусах"],
    DegreesErrorInvalid = ["not a valid degree value", "недопустимое значение в градусах"],
    DegreesErrorTooPrecise = [
        "use at most three decimal places in degrees",
        "не больше трёх знаков после запятой в градусах"
    ],
    DegreesErrorOutOfRange = ["angle is outside the supported range", "угол выходит за поддерживаемый диапазон"],
    NumberInvalid = ["enter a number", "введите число"],
    NumberDivideByZero = ["cannot divide by zero", "деление на ноль невозможно"],
    NumberOverflow = ["the result is too large", "результат слишком велик"],
    NumberNonFinite = ["the result is not a finite number", "результат не является конечным числом"],
    ExpressionUnknownFunction = ["unknown function", "неизвестная функция"],
    ExpressionUnknownVariable = ["unknown variable", "неизвестная переменная"],
    ExpressionUnknownUnit = ["unknown unit", "неизвестная единица"],
    ExpressionUnitMismatch = ["the units do not match", "единицы несовместимы"],
    ExpressionArguments = ["wrong number of arguments", "неверное число аргументов"],
    ExpressionTooLong = ["the expression is too long", "слишком длинное выражение"],
    ExpressionTooDeep = ["the expression is too deeply nested", "слишком глубокая вложенность выражения"],
    ExpressionTooMany = ["too many expressions or variables", "слишком много выражений или переменных"],
    ExpressionDomain = [
        "the calculation is outside the function's domain",
        "вычисление вне области определения функции"
    ],
    ExpressionAngleUnit = [
        "sin, cos and tan need an angle in deg or rad",
        "sin, cos и tan требуют угол в deg или rad"
    ],
    Pivot = ["Pivot", "Точка вращения"],
    PivotNotEditable = ["The stored pivot is not editable.", "Сохранённую точку вращения нельзя редактировать."],
    Center = ["Center", "Центр"],

    // ── Exact-distance fields ───────────────────────────────────────────────
    DistanceCentred = ["Centred", "По центру"],
    DistanceNoNeighbour = ["No surface in this direction", "В этом направлении нет поверхности"],
    DistanceOutOfVoid = ["The distance does not fit the void", "Расстояние не помещается в пустоту"],
    DistanceLockedFace = [
        "The opposite face is locked; this distance would resize the part",
        "Противоположная грань закреплена: это расстояние изменит размер детали"
    ],
    DistanceLocked = ["Locked at {} mm", "Закреплено: {} мм"],

    // ── The tool card ───────────────────────────────────────────────────────
    ToolGapLow = ["Low gap", "Нижний зазор"],
    ToolGapHigh = ["High gap", "Верхний зазор"],
    ToolCount = ["Count", "Количество"],

    // ── The render place ────────────────────────────────────────────────────
    Render = ["Render", "Рендер"],
    RenderTitle = ["Render", "Рендер"],
    RenderHint = ["The final render of this scene", "Финальный рендер этой сцены"],
    RenderOf = ["A still image of “{}”, drawn by the final render.", "Неподвижное изображение «{}», нарисованное финальным рендером."],
    RenderScene = ["Scene: {}", "Сцена: {}"],
    RenderCameraLine = ["Camera: {}", "Камера: {}"],
    RenderViewCamera = ["the view in front", "вид на экране"],
    RenderCameraFree = ["Free orbit", "Свободная орбита"],
    RenderCameraLabel = ["Render camera", "Камера рендера"],
    RenderCameraChooseHint = [
        "Choose which scene camera the render is from; the document's active camera does not change",
        "Выберите, из какой камеры сцены идёт рендер; активная камера документа не меняется"
    ],
    RenderViewCameraName = ["View on screen", "Вид на экране"],
    RenderCameraReset = ["Reset to chosen camera", "Сбросить к выбранной камере"],
    RenderCameraResetShort = ["Reset", "Сброс"],
    RenderCameraResetHint = [
        "Return to the camera chosen for this render; the picture is redrawn from it",
        "Вернуться к выбранной для рендера камере; изображение перерисуется с неё"
    ],
    RenderCameraHint = [
        "Drag to orbit the camera, right-drag to pan, wheel to zoom; releasing redraws the picture",
        "Тяните, чтобы вращать камеру, правой — сдвинуть, колесом — приблизить; после отпускания изображение перерисуется"
    ],
    RenderModeView = ["View", "Просмотр"],
    RenderModeCamera = ["Camera", "Камера"],
    RenderModeRegion = ["Region", "Область"],
    RenderModeViewHint = [
        "Move and zoom the picture; the camera and the render stay as they are",
        "Двигать и приближать картинку; камера и рендер не меняются"
    ],
    RenderModeCameraHint = [
        "Orbit the scene; releasing the drag redraws the picture",
        "Вращать сцену; после отпускания изображение перерисуется"
    ],
    RenderModeRegionHint = [
        "Drag a rectangle on the picture to set the render area; the Frame card fields follow, Escape cancels the drag",
        "Проведите прямоугольник по изображению, чтобы задать область рендера; поля карточки «Кадр» следуют за ней, Escape отменяет"
    ],
    RenderViewHint = [
        "Drag to move the picture, wheel to zoom",
        "Тяните, чтобы двигать картинку, колесом — приблизить"
    ],
    RenderRegionHint = [
        "Drag a rectangle to set the render area; wheel zooms, right-drag moves the picture",
        "Проведите прямоугольник, чтобы задать область рендера; колесо приближает, правая кнопка двигает картинку"
    ],
    RenderDraftBadge = ["Draft preview", "Черновик"],
    RenderOverlayQuick = ["Quick render", "Быстрый рендер"],
    RenderOverlayQuickHint = [
        "Draw a quick preview of this camera frame inside the view; the scene and the document are not changed",
        "Быстро построить превью этого кадра камеры прямо в виде; сцена и документ не изменяются"
    ],
    RenderOverlayQuickPinnedHint = [
        "Draw a quick preview of this pinned camera frame inside the view; the scene and the document are not changed",
        "Быстро построить превью этого закреплённого кадра камеры прямо в виде; сцена и документ не изменяются"
    ],
    RenderOverlayQuickBusyHint = [
        "A preview is already open for this camera; use the strip to cancel, hide, render again or clear it",
        "Превью этого кадра уже открыто; отмените, скройте, перерисуйте или очистите его на полосе"
    ],
    RenderOverlayCancelHint = [
        "Stop the in-flight preview and drop its partial plate",
        "Остановить идущий расчёт превью и убрать частичное изображение"
    ],
    RenderOverlayAgain = ["Render again", "Перерисовать"],
    RenderOverlayAgainHint = [
        "Draw the current scene and render settings again inside this camera frame",
        "Заново построить текущую сцену и настройки рендера в этом кадре камеры"
    ],
    RenderOverlayHide = ["Hide", "Скрыть"],
    RenderOverlayHideHint = [
        "Hide the preview plate and badge; the picture and a running render are kept",
        "Скрыть изображение и метку превью; картинка и идущий расчёт сохраняются"
    ],
    RenderOverlayShow = ["Show", "Показать"],
    RenderOverlayShowHint = [
        "Show the kept preview plate again without rendering it",
        "Показать сохранённое превью снова без повторного расчёта"
    ],
    RenderOverlayClear = ["Clear render", "Очистить рендер"],
    RenderOverlayClearHint = [
        "Cancel the preview and remove its plate, returning to the plain camera view",
        "Отменить превью и убрать изображение, вернувшись к обычному виду камеры"
    ],
    RenderOverlayReady = ["Ready", "Готово"],
    RenderOverlayProgress = ["Rendering… {}", "Рендер… {}"],
    RenderOverlayOutOfDate = [
        "The scene or render settings changed — Render again redraws this preview.",
        "Сцена или настройки рендера изменились — «Перерисовать» обновит это превью."
    ],
    RenderOverlayFailed = ["The preview stopped: {}", "Превью остановлено: {}"],
    RenderDraftNote = [
        "Draft preview while the camera moves; release to redraw the full picture",
        "Черновик для наведения камеры; после отпускания изображение перерисуется полностью"
    ],
    RenderCardFrame = ["Frame", "Кадр"],
    RenderCardLight = ["Light", "Свет"],
    RenderCardEnvironment = ["Environment", "Окружение"],
    RenderEnvironmentMode = ["Map or sky", "Карта или небо"],
    RenderEnvironmentNone = ["None", "Нет"],
    RenderEnvironmentHdri = ["HDRI map", "HDRI-карта"],
    RenderEnvironmentSky = ["Physical sky", "Физическое небо"],
    RenderEnvironmentPath = ["Map file", "Файл карты"],
    RenderEnvironmentPathHint = ["Equirectangular .hdr picture, relative to the scene file", "Эквирректангулярная .hdr-картинка относительно файла сцены"],
    RenderEnvironmentStandard = ["Standard map", "Стандартная карта"],
    RenderEnvironmentStandardHint = ["Bundled standard map; choose Custom file to use a .hdr path below", "Встроенная стандартная карта; выберите «Свой файл», чтобы указать путь к .hdr ниже"],
    RenderEnvironmentCustomMap = ["Custom file", "Свой файл"],
    RenderEnvironmentLightingSet = ["Basic lighting", "Базовый свет"],
    RenderEnvironmentStudioSet = ["Reflection studio", "Студия отражений"],
    RenderEnvironmentBrightDaylight = ["Bright daylight", "Нейтральный дневной"],
    RenderEnvironmentOvercastSoft = ["Overcast soft", "Пасмурный мягкий"],
    RenderEnvironmentWarmSunrise = ["Warm sunrise", "Тёплый рассвет"],
    RenderEnvironmentBlueHour = ["Blue hour", "Сумерки"],
    RenderEnvironmentDarkStudio = ["Dark studio softboxes", "Тёмная студия"],
    RenderEnvironmentHighKeyStudio = ["High-key studio", "Светлая студия"],
    RenderEnvironmentGoldenWindow = ["Golden window light", "Тёплый оконный свет"],
    RenderEnvironmentRainyCoolDay = ["Rainy cool day", "Дождливый день"],
    RenderEnvironmentVerticalStrip = ["Vertical Strip", "Вертикальные полосы"],
    RenderEnvironmentHorizontalStrip = ["Horizontal Strip", "Горизонтальные полосы"],
    RenderEnvironmentOverheadSoftbox = ["Overhead Softbox", "Верхний софтбокс"],
    RenderEnvironmentFourCornerStudio = ["Four Corner Studio", "Студия четырёх углов"],
    RenderEnvironmentWarmCoolSplit = ["Warm / Cool Split", "Тёплый / холодный свет"],
    RenderEnvironmentSatinMaterial = ["Satin Material", "Сатиновые материалы"],
    RenderEnvironmentApply = ["Apply", "Применить"],
    RenderEnvironmentRotation = ["Rotation", "Поворот"],
    RenderEnvironmentIntensity = ["Map intensity", "Яркость карты"],
    RenderEnvironmentSunElevation = ["Sun elevation", "Высота солнца"],
    RenderEnvironmentSunAzimuth = ["Sun azimuth", "Азимут солнца"],
    RenderEnvironmentTurbidity = ["Turbidity", "Мутность"],
    RenderEnvironmentSkyIntensity = ["Sky intensity", "Яркость неба"],
    RenderEnvironmentHint = ["A standard map loads from the program; a custom path is relative to the scene file, and a missing or malformed map refuses the render.", "Стандартная карта загружается из программы; свой путь задаётся относительно файла сцены, а отсутствующая или повреждённая карта отменяет рендер."],
    SectionIes = ["Photometry", "Фотометрия"],
    LightIesPath = ["Profile file", "Файл профиля"],
    LightIesPathHint = ["IESNA LM-63 type C profile path", "Путь к профилю IESNA LM-63 типа C"],
    LightIesLoad = ["Load", "Загрузить"],
    LightIesClear = ["Clear", "Очистить"],
    LightIesNone = ["No photometric profile", "Профиль не задан"],
    LightIesShape = ["{} × {} candela table", "Таблица кд {} × {}"],
    LightIesHint = ["The profile shapes this lamp's beam; the lamp keeps its watts.", "Профиль задаёт форму луча; мощность светильника сохраняется."],
    LightIesReadFailed = ["The IES profile could not be read: {}", "Не удалось прочитать профиль IES: {}"],
    LightIesRefused = ["The IES profile is refused: {}", "Профиль IES отклонён: {}"],
    RenderWindowSummary = ["Window · {} samples", "Окно · {} сэмплов"],
    RenderSizeSummary = ["{} × {} · {} samples", "{} × {} · {} сэмплов"],
    RenderMenuImage = ["Render image", "Рендер изображения"],
    RenderMenuPlace = ["Render settings…", "Настройки рендера…"],
    RenderMenuImageHint = [
        "Open the render place and render the scene now (F12)",
        "Открыть место рендера и построить изображение сцены (F12)"
    ],
    RenderMenuPlaceHint = [
        "Open the render place without starting a run",
        "Открыть место рендера, не запуская построение"
    ],
    ShortcutRenderImage = ["Render image", "Рендер изображения"],
    RenderBack = ["Back to the scene", "Вернуться в сцену"],
    RenderGlobalLight = ["Global light", "Общий свет"],
    RenderGlobalLightHint = [
        "Built-in key light and studio fill the scene; off, only the scene's own lights illuminate the render",
        "Встроенный основной и студийный свет освещают сцену; выключено — только источники света сцены"
    ],
    RenderGlobalLightOff = [
        "Global light is off: only the scene's own lights illuminate the render",
        "Общий свет выключен: сцену освещают только источники света сцены"
    ],
    RenderSceneLights = ["Scene lights", "Источники света сцены"],
    RenderSceneLightsEmpty = ["This scene has no lights.", "В сцене нет источников света."],
    RenderLightParentHidden = [
        "Hidden with its parent in the tree; show the parent first",
        "Скрыт вместе с родителем в дереве; сначала покажите родителя"
    ],
    RenderLightSun = ["Sun", "Солнце"],
    RenderLightPoint = ["Point", "Точка"],
    RenderLightArea = ["Area", "Площадь"],
    RenderLightSpot = ["Spot", "Прожектор"],
    RenderArea = ["Frame area", "Область кадра"],
    RenderAreaFull = ["Whole scene", "Вся сцена"],
    RenderAreaCrop = ["Frame region", "Область кадра"],
    RenderAreaRegion = ["Around node", "Вокруг узла"],
    RenderAreaNeedsPicture = ["Render first", "Сначала выполните рендер"],
    RenderCropX = ["X", "X"],
    RenderCropY = ["Y", "Y"],
    RenderCropWidth = ["Width", "Ширина"],
    RenderCropHeight = ["Height", "Высота"],
    RenderRegion = ["Node", "Узел"],
    RenderRegionNone = ["Choose a node", "Выберите узел"],
    RenderRegionEmpty = ["This scene has no node to frame.", "В сцене нет узла для кадра."],
    RenderRegionMissing = ["Choose a node to frame", "Выберите узел для кадра"],
    RenderCropDisabled = [
        "Choose Crop rectangle above to edit the rectangle",
        "Выберите «Фрагмент» выше, чтобы изменить прямоугольник"
    ],
    RenderRegionDisabled = [
        "Choose Around node above to pick a node",
        "Выберите «Вокруг узла» выше, чтобы указать узел"
    ],
    RenderCropOutside = [
        "The crop {}×{} at {},{} leaves the {}×{} frame",
        "Фрагмент {}×{} в точке {},{} выходит за кадр {}×{}"
    ],
    RenderCropTooSmall = [
        "A crop side is at least {} pixels, and {}×{} was asked for",
        "Сторона фрагмента не меньше {} пикселей, а задано {}×{}"
    ],
    RenderLightMix = ["Multilight", "Мультисвет"],
    RenderLightMixHint = [
        "The next render keeps each scene light separately, so the switches, strength and colour below recompose the kept picture without tracing again; the scene's lights are unchanged",
        "Следующий рендер сохраняет каждый источник отдельно: переключатели, сила и цвет ниже заново собирают готовое изображение без расчёта; источники сцены не меняются"
    ],
    RenderLightMixActive = [
        "Editing the kept picture's light mix; the scene's lights are unchanged",
        "Правка смеси света готового изображения; источники сцены не меняются"
    ],
    RenderLightMixRowHint = ["Switch this light in the kept mix", "Включить или выключить источник в смеси"],
    RenderLightMixStrengthHint = [
        "Strength of this light in the kept mix (%)",
        "Сила этого источника в смеси (%)"
    ],
    RenderLightMixColourHint = ["Colour of this light in the kept mix", "Цвет этого источника в смеси"],
    RenderAtmosphere = ["Atmosphere", "Атмосфера"],
    RenderAtmosphereNone = ["None", "Нет"],
    RenderAtmosphereSoft = ["Soft studio", "Мягкая студия"],
    RenderAtmosphereDaylight = ["Daylight", "Дневной свет"],
    RenderDenoise = ["Denoise", "Шумоподавление"],
    RenderDenoiseHint = [
        "Softens the noise with the picture's own surfaces; off, the samples are shown as they are",
        "Убирает шум по собственным поверхностям изображения; выключено — показываются сами сэмплы"
    ],
    RenderDenoiseStrength = ["Strength", "Сила"],
    RenderDenoiseOff = [
        "Turn Denoise on to set its strength",
        "Включите шумоподавление, чтобы задать силу"
    ],
    RenderNeural = ["Learned denoise", "Нейрофильтр"],
    RenderNeuralNext = ["next render", "след. рендер"],
    RenderNeuralHint = [
        "Refines the filtered picture with the learned network on the next render; most visible at 8–32 samples",
        "Уточняет отфильтрованное изображение обученной сетью при следующем рендере; заметнее всего на 8–32 сэмплах"
    ],
    RenderNeuralOff = [
        "Turn Denoise on in Adjust to use the learned filter",
        "Включите шумоподавление во вкладке «Коррекция», чтобы использовать нейрофильтр"
    ],
    RenderPreviewFit = ["Fit", "Вписать"],
    RenderPreviewFitHint = ["Fit the whole picture in the room", "Вписать всё изображение в область"],
    RenderPreviewActual = ["1:1", "1:1"],
    RenderPreviewActualHint = ["Show one image pixel per screen pixel", "Показать один пиксель изображения на пиксель экрана"],
    RenderPreset = ["{} — {}", "{} — {}"],
    RenderPresetLabel = ["Preset", "Пресет"],
    RenderPresetDraft = ["Draft", "Черновик"],
    RenderPresetWindow = ["window", "окно"],
    RenderPresetScreen720 = ["Screen 720p", "Экран 720p"],
    RenderPresetScreenFullHd = ["Screen Full HD", "Экран Full HD"],
    RenderPresetScreenQhd = ["Screen QHD", "Экран QHD"],
    RenderPresetScreen4k = ["Screen 4K", "Экран 4K"],
    RenderPresetPrintA5 = ["Print A5", "Печать A5"],
    RenderPresetPrint = ["Print A4", "Печать A4"],
    RenderPresetPhoto10x15 = ["Photo 10 × 15", "Фото 10 × 15"],
    RenderPresetPhoto13x18 = ["Photo 13 × 18", "Фото 13 × 18"],
    RenderPresetCustom = ["Custom size", "Свой размер"],
    RenderCameraSize = ["Camera size — {} × {}", "Размер камеры — {} × {}"],
    RenderCameraSizeNone = ["Camera size — pick a scene camera", "Размер камеры — выберите камеру сцены"],
    RenderCameraSizeHint = [
        "Set the picture size to the chosen camera's frame; samples stay as they are",
        "Взять размер изображения из выбранной камеры; число сэмплов не меняется"
    ],
    RenderWidth = ["Width", "Ширина"],
    RenderHeight = ["Height", "Высота"],
    RenderTabSetup = ["Setup", "Настройка"],
    RenderTabAdjust = ["Adjust", "Коррекция"],
    RenderCardShot = ["Shot", "Кадр"],
    RenderCardBrightnessColour = ["Brightness and colour", "Яркость и цвет"],
    RenderCardNoise = ["Noise", "Шум"],
    RenderCardEffects = ["Effects", "Эффекты"],
    RenderSize = ["Size", "Размер"],
    RenderQuality = ["Quality", "Качество"],
    RenderQualityDraft = ["Draft", "Черновик"],
    RenderQualityGood = ["Good", "Хорошее"],
    RenderQualityFinal = ["Final", "Финал"],
    RenderQualityCustom = ["Custom", "Своё"],
    RenderQualityDraftHint = ["8 samples, 8 bounces", "8 сэмплов, 8 отражений"],
    RenderQualityGoodHint = ["32 samples, 12 bounces", "32 сэмпла, 12 отражений"],
    RenderQualityFinalHint = ["512 samples, 12 bounces", "512 сэмплов, 12 отражений"],
    RenderQualityCustomHint = ["Advanced values differ from the quality presets", "Параметры «Дополнительно» отличаются от пресетов качества"],
    RenderAdjustDisabled = ["Render first", "Сначала выполните рендер"],
    RenderAdjustDisabledHint = [
        "Render a picture before adjusting its colour and noise",
        "Сначала выполните рендер, чтобы корректировать цвет и шум"
    ],
    RenderResetAdjustments = ["Reset adjustments", "Сбросить коррекцию"],
    RenderResetAdjustmentsHint = [
        "Reset exposure, look, noise and kept light mix to their defaults without tracing",
        "Сбросить экспозицию, тон, шум и смесь света к значениям по умолчанию без расчёта"
    ],
    RenderDenoiseNeedsRender = [
        "The kept picture has no denoised copy. Render again to apply Denoise.",
        "У готового изображения нет отфильтрованной копии. Выполните рендер снова, чтобы применить шумоподавление."
    ],
    RenderOutOfDate = ["Out of date", "Устарело"],
    RenderEnvironmentPickerHint = [
        "Choose a standard map by its preview, or a custom .hdr file",
        "Выберите стандартную карту по превью или свой файл .hdr"
    ],
    RenderCardSaveOptions = ["Save options", "Параметры сохранения"],
    RenderSamples = ["Samples", "Сэмплы"],
    RenderPerformanceMode = ["Performance", "Производительность"],
    RenderPerformanceInteractive = ["Interactive", "Интерактивный"],
    RenderPerformanceBalanced = ["Balanced", "Сбалансированный"],
    RenderPerformanceMaximum = ["Maximum", "Максимум"],
    RenderPerformanceInteractiveHint = [
        "Preview: 8 ms GPU batches, smallest adaptive preview (320–480 px, up to 15 FPS). Final Render is never reduced.",
        "Превью: батчи GPU 8 мс, наименьшее адаптивное превью (320–480 px, до 15 кадр/с). Финальный рендер не ухудшается."
    ],
    RenderPerformanceBalancedHint = [
        "Preview: 8 ms interactive and 16 ms progressive GPU batches, adaptive 320–960 px (up to 10 FPS). Default; Final Render is never reduced.",
        "Превью: батчи GPU 8 мс для интерактива и 16 мс для прогрессива, адаптивно 320–960 px (до 10 кадр/с). По умолчанию; финальный рендер не ухудшается."
    ],
    RenderPerformanceMaximumHint = [
        "Preview: 256 ms GPU batches for throughput, adaptive up to 960 px (up to 2 FPS). Final Render keeps full quality and its own explicit target.",
        "Превью: батчи GPU 256 мс для пропускной способности, адаптивно до 960 px (до 2 кадр/с). Финальный рендер сохраняет полное качество и собственную явную цель."
    ],
    RenderTimeBudget = ["Time budget", "Бюджет времени"],
    RenderBounces = ["Bounces", "Отражения"],
    RenderBouncesHint = [
        "Most light bounces one path takes; fewer are cleaner and faster but lose deep indirect light",
        "Максимум отражений одного луча; меньше — чище и быстрее, но теряется глубокий непрямой свет"
    ],
    RenderClamp = ["Sample clamp", "Порог сэмпла"],
    RenderClampHint = [
        "Ceiling on one sample's linear radiance; 0 is off and a lower number tames bright fireflies",
        "Потолок яркости одного сэмпла; 0 — выключено, меньшее значение гасит яркие «светлячки»"
    ],
    RenderIrradianceCache = ["Light cache", "Кэш света"],
    RenderIrradianceCacheHint = [
        "Caches diffuse indirect light in a world-space grid for the next render; glossy paths stay traced",
        "Кэширует диффузный непрямой свет в мировой сетке для следующего рендера; глянцевые пути считаются как прежде"
    ],
    RenderCacheResolution = ["Cache cells", "Ячейки кэша"],
    RenderCacheResolutionHint = [
        "Grid cells along the scene's longest side, 4 to 32; finer resolves sharper indirect edges",
        "Ячеек сетки вдоль длинной стороны сцены, от 4 до 32; больше — точнее непрямые границы"
    ],
    RenderCacheResolutionOff = [
        "Turn Light cache on to set cells",
        "Включите кэш света, чтобы задать ячейки"
    ],
    RenderExposure = ["Exposure", "Экспозиция"],
    RenderStudio = ["Studio", "Студия"],
    RenderVolume = ["Volume", "Объём"],
    RenderVolumeEnable = ["Light shafts in dust", "Лучи света в пыли"],
    RenderVolumeHint = [
        "Direct sun and lamp shafts scattered by dust; air stays clear outside the light, off leaves the picture unchanged",
        "Лучи солнца и ламп, рассеянные пылью; вне света воздух прозрачен, выкл. оставляет изображение без изменений"
    ],
    RenderVolumeEmitters = ["Emitting faces in dust", "Светящиеся грани в пыли"],
    RenderVolumeEmittersHint = [
        "Whether emissive materials scatter light into the dust",
        "Рассеивают ли светящиеся материалы свет в пыли"
    ],
    RenderVolumeEnvironment = ["Environment in dust", "Окружение в пыли"],
    RenderVolumeEnvironmentHint = [
        "Whether the sky dome, HDRI and studio environment scatter into the dust",
        "Рассеивают ли небо, HDRI и студия свет в пыли"
    ],
    RenderVolumeDensity = ["Density", "Плотность"],
    RenderVolumeDensityHint = [
        "Dust scattering strength per metre, 0 to 2 1/m; higher makes the shafts stronger",
        "Сила рассеяния пыли на метр, от 0 до 2 1/м; выше — лучи ярче"
    ],
    RenderVolumeColor = ["Colour", "Цвет"],
    RenderVolumeColorHint = ["Linear RGB scattering tint of the dust", "Линейный RGB оттенок рассеяния пыли"],
    RenderVolumeBrightness = ["Brightness", "Яркость"],
    RenderVolumeBrightnessHint = [
        "Multiplier on the scattered light, 0 to 400 %",
        "Множитель рассеянного света, от 0 до 400 %"
    ],
    RenderVolumeFalloff = ["Falloff", "Затухание"],
    RenderVolumeFalloffHint = [
        "Distance and height fade of the dust in metres; 0.5 to 50 m",
        "Затухание пыли по расстоянию и высоте в метрах; от 0.5 до 50 м"
    ],
    RenderVolumeNoiseScale = ["Noise scale", "Масштаб шума"],
    RenderVolumeNoiseScaleHint = [
        "World-space dust band size in metres; 0.05 to 5 m",
        "Размер полос пыли в пространстве, в метрах; от 0.05 до 5 м"
    ],
    RenderVolumeBandDepth = ["Band depth", "Глубина полос"],
    RenderVolumeBandDepthHint = [
        "How strongly the dust bands modulate density, 0 to 100 %; full depth leaves empty gaps",
        "Насколько полосы пыли меняют плотность, от 0 до 100 %; полная глубина даёт пустые разрывы"
    ],
    RenderVolumeAnisotropy = ["Anisotropy", "Анизотропия"],
    RenderVolumeAnisotropyHint = [
        "Henyey-Greenstein g: positive makes forward light shafts, negative scatters back",
        "Хеньи-Гринштейн g: положительная усиливает лучи вперёд, отрицательная рассеивает назад"
    ],
    RenderCardLook = ["Look", "Тон"],
    RenderLookCurve = ["Curve", "Кривая"],
    RenderLookCurveFilmic = ["Filmic", "Плёночная"],
    RenderLookCurveAgx = ["AgX", "AgX"],
    RenderLookTemperature = ["Temperature", "Температура"],
    RenderLookTint = ["Tint", "Оттенок"],
    RenderLookGlare = ["Glare", "Свечение"],
    RenderLookGlareThreshold = ["Glare threshold", "Порог свечения"],
    RenderLookGlareRadius = ["Glare radius", "Радиус свечения"],
    RenderLookContrast = ["Contrast", "Контраст"],
    RenderLookSaturation = ["Saturation", "Насыщенность"],
    RenderLookVignette = ["Vignette", "Виньетка"],
    RenderLookAberration = ["Aberration", "Аберрация"],
    RenderSave = ["Save", "Сохранение"],
    RenderSaveAs = ["Save as…", "Сохранить как…"],
    RenderSaveButton = ["Save…", "Сохранить…"],
    RenderSaveNothing = ["Nothing to save until Render draws a picture.", "Сохранять нечего, пока «Рендерить» не построит изображение."],
    RenderSavedTo = ["Saved to {}", "Записано в {}"],
    RenderSaveFailed = ["The picture could not be saved: {}", "Изображение не удалось сохранить: {}"],
    RenderStart = ["Render", "Рендерить"],
    RenderCancel = ["Cancel", "Отменить"],
    RenderAperture = ["Aperture radius", "Радиус диафрагмы"],
    RenderFocus = ["Focus distance", "Дистанция фокуса"],
    RenderNeedsSize = ["Name a size for the image.", "Укажите размер изображения."],
    RenderSamplesDone = ["{} of {} samples", "{} из {} сэмплов"],
    RenderDone = ["Written to {} — {}, {} samples", "Записано в {} — {}, {} сэмплов"],
    RenderCancelled = ["Cancelled; no image was written.", "Отменено; изображение не записано."],
    RenderFailed = ["The render stopped: {}", "Рендер остановлен: {}"],
    RenderElapsed = ["{} elapsed", "{} прошло"],
    RenderEstimate = ["about {} left", "осталось около {}"],
    RenderNoPicture = ["Press Render to draw the scene.", "Нажмите «Рендерить», чтобы построить изображение."],
    RenderPictureOlder = [
        "The picture is out of date; Render draws the current settings.",
        "Изображение устарело; «Рендерить» перерисует его с текущими настройками."
    ],
    RenderCardOutput = ["Output", "Вывод"],
    RenderCardQuality = ["Quality", "Качество"],
    RenderCardAdvanced = ["Advanced", "Дополнительно"],
    RenderCardLightEnvironment = ["Light & environment", "Свет и окружение"],
    RenderRegionDragHint = [
        "Choose Frame region and drag a rectangle over the picture to set it",
        "Выберите «Область кадра» и протяните рамку по изображению"
    ],
    RenderCameraSelectToEdit = [
        "Choose an authored camera to edit its projection, lens and focus here",
        "Выберите камеру сцены, чтобы изменить её проекцию, объектив и фокус здесь"
    ],
    RenderCardCamera = ["Camera settings", "Настройки камеры"],
    RenderCardSave = ["Save", "Сохранение"],
    RenderPresetPreview = ["Preview", "Превью"],
    RenderPresetFinal = ["Final", "Финал"],
    RenderPresetDraftDesc = ["Follows the window; a fast draft for framing", "Следует окну; быстрый черновик для кадрирования"],
    RenderPresetPreviewDesc = ["1920 × 1080 screen preview at 32 samples", "Экранное превью 1920 × 1080, 32 сэмпла"],
    RenderPresetFinalDesc = ["A4 print at 300 dpi, 512 samples", "Печать A4 300 dpi, 512 сэмплов"],
    RenderSettledBadge = ["Settled", "Готово"],
    RenderRenderingBadge = ["Rendering", "Рендер"],
    RenderEmptyTitle = ["No picture yet", "Изображения ещё нет"],
    RenderEmptyHint = [
        "Press Render to make a still of this scene with the camera and size above.",
        "Нажмите «Рендерить», чтобы построить кадр этой сцены с камерой и размером выше."
    ],
    RenderEmptyCamera = ["Camera: {}", "Камера: {}"],
    RenderEmptyPreset = ["Output: {} × {}, {} samples", "Вывод: {} × {}, {} сэмплов"],
    RenderSaveFormat = ["Format", "Формат"],
    RenderSaveFormatPng = ["PNG 8-bit", "PNG 8 бит"],
    RenderSaveFormatPng16 = ["PNG 16-bit", "PNG 16 бит"],
    RenderSaveFormatTiff16 = ["TIFF 16-bit", "TIFF 16 бит"],
    RenderSavePath = ["File", "Файл"],
    RenderSavePathHint = ["Where Save writes the picture; leave empty to choose it on save", "Куда сохраняется изображение; оставьте пустым, чтобы выбрать при сохранении"],
    RenderSaveBrowse = ["Browse…", "Обзор…"],
    RenderSaveOpenFolder = ["Open folder", "Открыть папку"],
    RenderSaveCopy = ["Copy", "Копировать"],
    RenderSaveCopied = ["Path copied", "Путь скопирован"],
    RenderSaveNoPath = ["Choose a path or save the picture first.", "Сначала выберите путь или сохраните изображение."],
    RenderEnvironmentBrowse = ["Choose…", "Выбрать…"],
    RenderEnvironmentSwatch = ["Swatch", "Образец"],
    RenderEnvironmentMapTitle = ["Choose an HDRI environment map", "Выберите HDRI-карту окружения"],
    RenderEnvironmentMapFiles = ["HDRI maps", "HDRI-карты"],
    RenderPane = ["Render pane", "Окно рендера"],
    RenderPaneTitle = ["Live render", "Живой рендер"],
    RenderPaneBack = ["Scene view", "Вид сцены"],
    RenderPaneSettings = ["Settings", "Настройки"],
    RenderPaneHint = [
        "Show this view as a live render while the other views keep editing the scene",
        "Показать этот вид как живой рендер, пока другие виды редактируют сцену"
    ],
    RenderPaneScene = ["Scene", "Сцена"],
    RenderPaneRender = ["Render", "Рендер"],
    RenderPaneActive = ["Active view", "Активный вид"],
    RenderPaneCamera = ["Camera", "Камера"],
    RenderPaneQuality = ["Quality", "Качество"],
    RenderPaneSamples = ["Samples", "Сэмплы"],
    RenderPaneStop = ["Stop", "Стоп"],
    RenderPaneRenderAction = ["Render", "Рендерить"],
    RenderPaneEmpty = [
        "Rendering this view live…",
        "Этот вид рендерится вживую…"
    ],

    // ── The material window ────────────────────────────────────────────────
    MaterialsTitle = ["Materials", "Материалы"],
    MaterialsTabMaterials = ["Materials", "Материалы"],
    MaterialsTabTextures = ["Textures", "Текстуры"],
    MaterialsCreateAsset = ["Create asset", "Создать ассет"],
    MaterialsCreateSurfaceHint = ["Create a shaded surface material", "Создать поверхностный материал"],
    MaterialsCreateLightHint = ["Create an emission-only light material", "Создать световой материал"],
    MaterialsCreateTexture = ["Texture", "Текстура"],
    MaterialsCreateTextureHint = [
        "Import a picture into the library's textures folder",
        "Импортировать картинку в папку textures/ библиотеки"
    ],
    MaterialsCreateIn = ["Create in: {}", "Создать в: {}"],
    MaterialsNewFolder = ["New folder", "Новая папка"],
    MaterialsNewFolderHint = ["New folder in {}", "Новая папка в {}"],
    MaterialsFolderName = ["Folder name", "Название папки"],
    MaterialsCreateFolder = ["Create folder", "Создать папку"],
    MaterialsFolderExists = ["The folder `{}` already exists.", "Папка `{}` уже существует."],
    MaterialsFolderCount = ["{} materials", "Материалов: {}"],
    MaterialsFolderCountOne = ["{} material", "Материалов: {}"],
    MaterialsFolderEmpty = ["This folder holds no material yet.", "В этой папке пока нет материалов."],
    MaterialsFolderContents = ["Its materials and folders are listed in the centre.", "Материалы и папки показаны в центре."],
    MaterialsRenameNode = ["Rename…", "Переименовать…"],
    MaterialsRenameNodeHint = [
        "Rename or move the selected library, folder or material",
        "Переименовать или переместить выбранную библиотеку, папку или материал"
    ],
    MaterialsRenameIn = ["Rename in: {}", "Переименовать в: {}"],
    MaterialsRenameField = ["New name or path", "Новое имя или путь"],
    MaterialsRenameConfirm = ["Rename", "Переименовать"],
    MaterialsRenameUnavailable = [
        "Only the workspace library's folders and records, or an external library's name, can be renamed here.",
        "Здесь можно переименовать папки и записи библиотеки рабочей области или имя внешней библиотеки."
    ],
    MaterialsSaveLibraryAs = ["Save library as…", "Сохранить библиотеку как…"],
    MaterialsSaveLibraryAsHint = [
        "Write a self-contained folder with library.json and its textures",
        "Записать отдельную папку с library.json и её текстурами"
    ],
    MaterialsLibraryMenu = ["Library actions ▾", "Действия библиотеки ▾"],
    MaterialsExportArchive = ["Export archive…", "Экспортировать архив…"],
    MaterialsExportArchiveHint = [
        "Pack library.json and its pictures into one .zip archive",
        "Упаковать library.json и его картинки в один архив .zip"
    ],
    MaterialsImportArchive = ["Import archive…", "Импортировать архив…"],
    MaterialsImportArchiveHint = [
        "Extract a library archive and connect it read-only as an external library",
        "Распаковать архив библиотеки и подключить его только для чтения как внешнюю библиотеку"
    ],
    MaterialsArchiveTitle = ["Choose a material library archive", "Выберите архив библиотеки материалов"],
    MaterialsArchiveSaveTitle = ["Save material library archive", "Сохранить архив библиотеки материалов"],
    MaterialsArchiveFiles = ["Material library archive (*.zip)", "Архив библиотеки материалов (*.zip)"],
    MaterialsPackageFolderTitle = [
        "Choose a folder for the material library package",
        "Выберите папку для пакета библиотеки материалов"
    ],
    MaterialsPackageWritten = ["Library package written to {}.", "Пакет библиотеки записан в {}."],
    MaterialsArchiveExported = ["Library archive written to {}.", "Архив библиотеки записан в {}."],
    MaterialsArchiveImported = ["Archive imported and connected from {}.", "Архив импортирован и подключён из {}."],
    MaterialsFolderRenamed = ["Folder moved to {}.", "Папка перемещена в {}."],
    MaterialsMaterialRenamed = ["Material renamed to {}.", "Материал переименован в {}."],
    MaterialsTextureRenamed = ["Texture renamed to {}.", "Текстура переименована в {}."],
    MaterialsLibraryRenamed = ["Library renamed to {}.", "Библиотека переименована в {}."],
    MaterialsRenameBlank = ["Type a name before renaming.", "Введите имя перед переименованием."],
    MaterialsTextureRename = ["Rename or move…", "Переименовать или переместить…"],
    MaterialsTextureRenameHint = [
        "Rename the selected workspace texture, or type a folder/name.png path under textures/ to move it; the records that name it follow",
        "Переименовать выбранную текстуру рабочей области или указать путь папка/имя.png внутри textures/, чтобы переместить её; называющие её записи обновятся"
    ],
    MaterialsTextureRenameIn = ["Rename or move texture: {}", "Переименовать или переместить текстуру: {}"],
    MaterialsTextureRenameField = ["Name or folder/name.png", "Имя или папка/имя.png"],
    MaterialsTextureReplace = ["Replace file…", "Заменить файл…"],
    MaterialsTextureReplaceHint = [
        "Choose a new PNG for this texture; the old picture is kept as a backup beside it",
        "Выбрать новый PNG для этой текстуры; старая картинка сохранится рядом как резервная копия"
    ],
    MaterialsTextureDuplicate = ["Duplicate", "Дублировать"],
    MaterialsTextureDuplicateHint = [
        "Copy this texture under a new name in its own folder",
        "Скопировать текстуру под новым именем в её папке"
    ],
    MaterialsTextureDelete = ["Delete texture", "Удалить текстуру"],
    MaterialsTextureDeleteHint = [
        "Remove this texture; its bytes are kept as a backup beside it",
        "Удалить текстуру; её байты сохранятся рядом как резервная копия"
    ],
    MaterialsTextureDeleteInUse = [
        "A material still names this texture; clear its slot first",
        "Эту текстуру всё ещё использует материал; сначала очистите его слот"
    ],
    MaterialPreviewModel = ["Model", "Модель"],
    MaterialPreviewModelPozitano = ["Pozitano", "Позитано"],
    MaterialPreviewModelHandle = ["Handle", "Ручка"],
    MaterialPreviewModelSupport = ["Bracket", "Кронштейн"],
    MaterialPreviewModelCarving = ["Carving", "Резьба"],
    MaterialPreviewModelChoose = ["Choose model…", "Выбрать модель…"],
    MaterialPreviewModelChooseHint = [
        "Use a model file (STL or binary glTF) of your own on the preview shape",
        "Использовать свой файл модели (STL или двоичный glTF) на форме предпросмотра"
    ],
    MaterialPreviewModelTitle = ["Choose a preview model", "Выберите модель для предпросмотра"],
    MaterialPreviewModelMissing = [
        "The preview model {} could not be read: {}",
        "Модель предпросмотра {} не прочитана: {}"
    ],
    MaterialPreviewModelUser = ["Your model: {}", "Ваша модель: {}"],
    MaterialsTexturesHeading = ["Texture assets", "Текстуры библиотеки"],
    MaterialsTexturePreview = ["Texture preview", "Предпросмотр текстуры"],
    MaterialsTextureSelect = [
        "Select a texture to see its picture and the materials that name it.",
        "Выберите текстуру, чтобы увидеть её картинку и использующие её материалы."
    ],
    MaterialsTextureLibrary = ["Library: {}", "Библиотека: {}"],
    MaterialsTextureUnused = [
        "No material names this texture yet.",
        "Пока ни один материал не использует эту текстуру."
    ],
    MaterialsTextureSlotMask = ["emission mask", "маска свечения"],
    MaterialsTextureReplaced = [
        "Texture replaced; the old picture is kept as {}.",
        "Текстура заменена; старая картинка сохранена как {}. "
    ],
    MaterialsTextureDuplicated = ["Texture copied to {}.", "Текстура скопирована в {}."],
    MaterialsTextureDeleted = ["Texture deleted; its bytes are kept as {}.", "Текстура удалена; её байты сохранены как {}."],
    MaterialsTextureMoved = ["Texture moved to {}.", "Текстура перемещена в {}."],
    MaterialsTextureShared = [
        "The texture is also named outside the workspace library; rename it there first.",
        "Текстура также используется вне библиотеки рабочей области; сначала переименуйте её там."
    ],
    MaterialsTextureNoFile = [
        "Only a picture stored in the workspace textures/ folder can be renamed.",
        "Переименовать можно только картинку из папки textures/ рабочей области."
    ],
    MaterialsTableType = ["Type", "Тип"],
    MaterialsTableSource = ["Source", "Источник"],
    MaterialsTableStatus = ["Status", "Статус"],
    MaterialsStatusModified = ["Modified", "Изменён"],
    MaterialsStatusNone = ["—", "—"],
    MaterialsTexturesEmpty = ["The library holds no texture yet.", "В библиотеке пока нет ни одной текстуры."],
    MaterialsTexturesCount = ["{} textures", "Текстур: {}"],
    MaterialsTexturesCountOne = ["{} texture", "Текстур: {}"],
    MaterialsTextureSize = ["{} × {}", "{} × {}"],
    MaterialsTextureUsedBy = ["Used by {} materials", "Используют материалов: {}"],
    MaterialsTextureUsedByOne = ["Used by {} material", "Используют материалов: {}"],
    MaterialSlotChoose = ["Choose a picture", "Выбрать картинку"],
    MaterialSlotReplace = ["Choose another picture", "Выбрать другую картинку"],
    MaterialSlotRemove = ["Remove the picture", "Убрать картинку"],
    MaterialHelpBase = [
        "Colour and surface response: roughness with its variation, metallic, IOR, transmission, specular and absorption.",
        "Цвет и отклик поверхности: шероховатость с разбросом, металличность, показатель преломления, пропускание, блики и поглощение."
    ],
    MaterialHelpDecor = [
        "Texture, tile size, offset, projection, turn and fibre direction of the board's decor.",
        "Текстура, размер плитки, смещение, проекция, поворот и направление волокна декора доски."
    ],
    MaterialHelpRelief = [
        "Height relief from the decor's brightness and an optional tangent-space normal map.",
        "Рельеф по яркости декора и необязательная карта нормалей в касательном пространстве."
    ],
    MaterialHelpCoat = [
        "A transparent layer over the base: weight, gloss, its own IOR and tint.",
        "Прозрачный слой над основой: вес, глянец, собственный показатель преломления и оттенок."
    ],
    MaterialHelpEmission = [
        "Colour and strength of the light the surface emits.",
        "Цвет и сила света, который излучает поверхность."
    ],
    MaterialHelpLight = [
        "Light is an emission-only asset: the type is chosen at creation and never switched. A closed sphere with outward normals emits outwards in every direction; scene lamps stay separate light objects.",
        "Свет — отдельный тип материала: задаётся при создании и не переключается. Закрытый шар с наружными нормалями светит наружу во все стороны; светильники сцены остаются отдельными объектами."
    ],
    MaterialHelpPreview = [
        "The preview is view state: drag to orbit, right-drag to pan, scroll to zoom; shape and environment never enter the document.",
        "Превью — состояние вида: потяните, чтобы повернуть, тяните правой кнопкой, чтобы сдвинуть, колесо — приблизить; форма и окружение не попадают в документ."
    ],
    MaterialPreviewShapeFlat = ["Flat panel: grain on a board", "Плоская панель: декор на доске"],
    MaterialPreviewShapeCube = ["Cube: projection on every face", "Куб: проекция на все грани"],
    MaterialPreviewShapeSphere = ["Sphere: highlights and roughness", "Шар: блики и шероховатость"],
    MaterialPreviewShapeModel = ["Model: a preset or a custom part", "Модель: готовая или своя деталь"],
    MaterialPreviewEnvDark = [
        "Dark studio: low key, highlights and emission",
        "Тёмная студия: низкий ключ, блики и свечение"
    ],
    MaterialPreviewEnvRoom = [
        "Studio room: softboxes, wall and floor",
        "Студийная комната: софтбоксы, стена и пол"
    ],
    MaterialPreviewEnvLight = ["Light studio: check dark materials", "Светлая студия: проверка тёмных материалов"],
    MaterialPreviewLive = ["Live", "Живое"],
    MaterialPreviewPaused = ["Paused", "Пауза"],
    MaterialPreviewLiveHint = [
        "Redraw the preview when the draft changes",
        "Перерисовывать превью при изменении черновика"
    ],
    MaterialPreviewRenderOnce = ["Render once", "Отрисовать раз"],
    MaterialPreviewRenderOnceHint = ["Trace one frame of the preview now", "Отрисовать один кадр превью сейчас"],
    MaterialPreviewPixels = ["{} px", "{} px"],
    MaterialPreviewResolution = ["Preview resolution", "Разрешение превью"],
    MaterialPreviewSamplesHint = [
        "Samples per pixel traced for the preview",
        "Сэмплов на пиксель для превью"
    ],
    MaterialPreviewTurn = ["Turn preview model", "Повернуть модель превью"],
    MaterialPreviewTurnHint = [
        "Turn the showed model a quarter turn clockwise",
        "Повернуть показанную модель на четверть оборота по часовой стрелке"
    ],
    MaterialPreviewPin = ["Pin preview", "Закрепить превью"],
    MaterialPreviewPinHint = [
        "Keep this asset in the preview while another is chosen",
        "Оставить этот ассет в превью при выборе другого"
    ],
    MaterialsOpen = ["Materials…", "Материалы…"],
    MaterialsOpenHint = [
        "The records this render draws its boards, bands and handles with",
        "Записи, которыми рендер рисует доски, кромку и фурнитуру"
    ],
    MaterialsEmpty = ["The library holds no material yet.", "В библиотеке пока нет ни одного материала."],
    MaterialsLibraryStandard = ["Standard library", "Стандартная библиотека"],
    MaterialsLibraryWorkspace = ["Workspace library", "Библиотека рабочей области"],
    MaterialsLibraryScene = ["Scene materials", "Материалы сцены"],
    MaterialsReadOnly = [
        "This library is read-only; copy the record to the workspace to change it.",
        "Эта библиотека только для чтения; скопируйте материал в рабочую область, чтобы изменить его."
    ],
    MaterialsConnectLibrary = ["Connect library…", "Подключить библиотеку…"],
    MaterialsConnectLibraryHint = [
        "Choose a folder holding library.json and its textures/ folder",
        "Выберите папку с library.json и папкой textures/"
    ],
    MaterialsDisconnect = ["Disconnect", "Отключить"],
    MaterialsDuplicate = ["Copy to workspace", "Копировать в рабочую область"],
    ChooseMaterialLibraryTitle = ["Choose a material library folder", "Выберите папку библиотеки материалов"],
    MaterialLibraryFolder = ["Material library", "Библиотека материалов"],
    MaterialsNoFolder = [
        "The workspace has no settings folder, so a library cannot be written.",
        "У рабочей области нет папки настроек, поэтому библиотеку некуда записать."
    ],
    MaterialsUpgradeNeedsAct = [
        "The workshop material library needs an upgrade; open Materials to upgrade it or keep the standard set.",
        "Библиотеку материалов мастерской нужно обновить; откройте «Материалы», чтобы обновить её или оставить стандартный набор."
    ],
    MaterialsUpgradeHeading = [
        "The workshop material library needs an upgrade",
        "Библиотеку материалов мастерской нужно обновить"
    ],
    MaterialsUpgradeOffer = [
        "{} declares schema {}; this build reads {}. Upgrade it to keep its records in the current schema; the old file is kept as {}.",
        "{} объявляет схему {}; эта сборка читает {}. Обновите библиотеку, чтобы сохранить записи в текущей схеме; старый файл останется как {}."
    ],
    MaterialsUpgradeLibrary = ["Upgrade library", "Обновить библиотеку"],
    MaterialsUpgradeLibraryHint = [
        "Rewrite library.json in the schema this build reads, keeping the old file as a backup",
        "Переписать library.json в схеме, которую читает эта сборка, сохранив старый файл как резервную копию"
    ],
    MaterialsKeepStandard = ["Keep the standard set", "Оставить стандартный набор"],
    MaterialsKeepStandardHint = [
        "Keep drawing with the standard materials; the old file is left as it is",
        "Рисовать стандартными материалами; старый файл остаётся как есть"
    ],
    MaterialNew = ["New material", "Новый материал"],
    MaterialDefaultName = ["Material {}", "Материал {}"],
    MaterialNoFreeId = ["The library has no free number left.", "В библиотеке не осталось свободного номера."],
    MaterialDelete = ["Delete", "Удалить"],
    MaterialDeleteHint = [
        "The objects keep the reference and are drawn with the default material",
        "Объекты сохранят ссылку и будут нарисованы материалом по умолчанию"
    ],
    MaterialName = ["Name", "Название"],
    MaterialId = ["material {}", "материал {}"],
    MaterialNumber = ["#{}", "#{}"],
    MaterialGroup = ["Folder", "Папка"],
    MaterialGroupHint = [
        "The folder this record is grouped under in the list",
        "Папка, в которой запись сгруппирована в списке"
    ],
    MaterialUngrouped = ["No folder", "Без папки"],
    MaterialSave = ["Save", "Сохранить"],
    MaterialSaveHint = [
        "Write this record into the workspace library",
        "Записать эту запись в библиотеку рабочей области"
    ],
    MaterialReset = ["Reset", "Сбросить"],
    MaterialResetDiscardHint = [
        "Discard the changes and return to the saved record",
        "Отбросить изменения и вернуться к сохранённой записи"
    ],
    MaterialResetStandardHint = [
        "Return the standard record from the library",
        "Вернуть стандартную запись из библиотеки"
    ],
    MaterialUnsaved = [
        "Save or reset this record before choosing another.",
        "Сохраните или сбросьте запись, прежде чем выбрать другую."
    ],
    MaterialModified = [
        "Modified standard record; Reset restores the original",
        "Изменённая стандартная запись; «Сбросить» вернёт исходную"
    ],
    MaterialFoldLibraryHint = ["Fold or unfold the library", "Свернуть или развернуть библиотеку"],
    MaterialFoldFolderHint = ["Fold or unfold the folder", "Свернуть или развернуть папку"],
    MaterialPreviewResetView = ["Reset view", "Сбросить вид"],
    MaterialPreviewResetViewHint = [
        "Return the 3D preview to its starting view",
        "Вернуть объёмный предпросмотр в исходное положение"
    ],
    MaterialPreviewControls = [
        "Drag to orbit, right-drag to pan, scroll to zoom",
        "Потяните, чтобы повернуть, тяните правой кнопкой, чтобы сдвинуть, колесо — приблизить"
    ],
    MaterialBase = ["Base", "Основа"],
    MaterialCoat = ["Coat", "Покрытие"],
    MaterialColour = ["Colour", "Цвет"],
    MaterialRoughness = ["Roughness", "Шероховатость"],
    MaterialRoughnessNoise = ["Roughness variation", "Разброс шероховатости"],
    MaterialHelpRoughnessNoise = [
        "A procedural variation of the base roughness: pattern, strength and cell size.",
        "Процедурный разброс шероховатости основы: узор, сила и размер ячейки."
    ],
    MaterialRoughnessPattern = ["Roughness pattern", "Рисунок шероховатости"],
    MaterialNoiseStrength = ["Strength", "Сила"],
    MaterialNoiseScale = ["Roughness scale", "Масштаб шероховатости"],
    MaterialNoiseFine = ["Fine", "Мелкий"],
    MaterialNoiseBrushed = ["Brushed", "Шлифованный"],
    MaterialNoiseGrain = ["Grain", "По волокну"],
    MaterialNoisePores = ["Pores", "Поры"],
    MaterialNoiseCloud = ["Cloud", "Облака"],
    MaterialMetallic = ["Metallic", "Металличность"],
    MaterialIor = ["IOR", "Показатель преломления"],
    MaterialTransmission = ["Transmission", "Пропускание"],
    MaterialAbsorption = ["Absorption", "Поглощение"],
    MaterialAbsorptionUnit = ["1/mm", "1/мм"],
    MaterialAbsorptionHint = [
        "Absorption acts on transmitted light; raise Transmission above zero to edit it.",
        "Поглощение действует на проходящий свет; увеличьте «Пропускание» выше нуля, чтобы изменить его."
    ],
    MaterialSpecular = ["Specular", "Блики"],
    MaterialSpecularHint = [
        "Reflection strength of the opaque base, 0 for a matte board and 1 for its full IOR Fresnel",
        "Сила отражения непрозрачной основы: 0 — матовая доска, 1 — полный Френель её показателя"
    ],
    MaterialEmission = ["Emission", "Свечение"],
    MaterialEmissionColour = ["Emission colour", "Цвет свечения"],
    MaterialEmissionStrength = ["Emission strength", "Сила свечения"],
    MaterialEmissionTemperatureMode = ["Temperature mode", "Режим температуры"],
    MaterialEmissionKelvin = ["Temperature, K", "Температура, K"],
    MaterialEmissionMask = ["Emission mask", "Маска свечения"],
    MaterialEmissionMaskNone = ["No mask", "Без маски"],
    MaterialEmissionDirectionality = ["Directionality", "Направленность"],
    MaterialEmissionNearStart = ["Near fade start", "Начало спада"],
    MaterialEmissionNearEnd = ["Near fade end", "Конец спада"],
    MaterialEmissionTwoSided = ["Two-sided", "Двусторонний"],
    MaterialHelpEmissionControls = [
        "Colour or temperature (one at a time), intensity 0..1000, a mask whose white emits and black hides, directionality 0..1 (0 evenly diffuses, 1 a column), a near fade from 0 to 10 m that removes the close-range hot spot and a two-sided switch.",
        "Цвет или температура (одно из двух), сила 0..1000, маска (белое светит, чёрное скрывает), направленность 0..1 (0 — ровно во все стороны, 1 — луч), спад у источника от 0 до 10 м, убирающий пересвет вблизи, и двусторонность."
    ],
    MaterialEmboss = ["Emboss", "Тиснение"],
    MaterialHelpEmboss = [
        "Tick Emboss to give the surface a generated relief. Pick a structure, choose a visual variation, then tune depth, board length and width, grain angle, grain stretch along the grain, ridge roughness and valley contrast. Save as map stores the current settings in the Procedural tab for another material; Generator settings are the raw recipe of a custom row.",
        "Включите «Тиснение», чтобы поверхность получила сгенерированный рельеф. Выберите структуру и видимый вариант, затем настройте глубину, длину и ширину доски, угол волокна, вытягивание волокна по длине, шероховатость гребня и контраст впадин. «Сохранить как карту» сохраняет текущие настройки на вкладке «Процедурные» для другого материала; «Настройки генератора» — исходный рецепт своего варианта."
    ],
    MaterialEmbossPattern = ["Pattern", "Узор"],
    MaterialEmbossPresetPg = ["Gloss lacquer", "Глянцевый лак"],
    MaterialEmbossPresetHg = ["High gloss", "Высокий глянец"],
    MaterialEmbossPresetPm = ["Matt film", "Матовая плёнка"],
    MaterialEmbossPresetSm = ["Silk matt", "Шелковисто-матовый"],
    MaterialEmbossPresetSt2 = ["Soft pearl", "Мягкий перламутр"],
    MaterialEmbossPresetSt15 = ["Office", "Офис"],
    MaterialEmbossPresetSt9 = ["Soft matt", "Мягкий мат"],
    MaterialEmbossPresetSt10 = ["Rough deep pores", "Глубокие поры"],
    MaterialEmbossPresetSt12 = ["Matt pores", "Матовые поры"],
    MaterialEmbossPresetSt22 = ["Linear pores", "Линейные поры"],
    MaterialEmbossPresetSt28 = ["Natural grain", "Естественное волокно"],
    MaterialEmbossPresetSt29 = ["Ambience", "Глубокие впадины"],
    MaterialEmbossPresetSt38 = ["Conifer", "Хвойное волокно"],
    MaterialEmbossPresetSt37 = ["Rift cracks", "Трещины и сучки"],
    MaterialEmbossPresetSt33 = ["Craft brushed", "Брашированное"],
    MaterialEmbossPresetSt36 = ["Rough grain", "Грубое волокно"],
    MaterialEmbossCustom = ["Custom", "Свой"],
    MaterialEmbossDepth = ["Depth", "Глубина"],
    MaterialEmbossLength = ["Board length", "Длина доски"],
    MaterialEmbossWidth = ["Board width", "Ширина доски"],
    MaterialEmbossGrainAngle = ["Grain angle", "Угол волокна"],
    MaterialEmbossSeed = ["Seed", "Код узора"],
    MaterialEmbossRoughness = ["Ridge roughness", "Шероховатость гребня"],
    MaterialEmbossContrast = ["Valley contrast", "Контраст впадин"],
    MaterialEmbossSettings = ["Generator settings", "Настройки генератора"],
    MaterialEmbossMicro = ["Fine grain", "Мелкое зерно"],
    MaterialEmbossFilm = ["Film", "Плёнка"],
    MaterialEmbossPebble = ["Pebble", "Шагрень"],
    MaterialEmbossBands = ["Bands", "Полосы"],
    MaterialEmbossFineLines = ["Fine lines", "Тонкие линии"],
    MaterialEmbossWarp = ["Warp", "Искажение"],
    MaterialEmbossBandWeight = ["Band depth", "Глубина полос"],
    MaterialEmbossFineWeight = ["Fine depth", "Глубина линий"],
    MaterialEmbossBreaks = ["Breaks", "Разрывы"],
    MaterialEmbossBandShape = ["Band shape", "Форма полос"],
    MaterialEmbossValley = ["Valleys", "Впадины"],
    MaterialEmbossFibre = ["Fibre", "Волокно"],
    MaterialEmbossFibreStretch = ["Grain stretch", "Вытягивание по длине"],
    MaterialEmbossFibreWarp = ["Fibre warp", "Искажение волокна"],
    MaterialEmbossFibreShape = ["Fibre shape", "Форма волокна"],
    MaterialEmbossPores = ["Pores", "Поры"],
    MaterialEmbossPoreLength = ["Pore length", "Длина пор"],
    MaterialEmbossPoreWidth = ["Pore width", "Ширина пор"],
    MaterialEmbossPoreDepth = ["Pore depth", "Глубина пор"],
    MaterialEmbossPoreJitter = ["Pore scatter", "Разброс пор"],
    MaterialEmbossPoreShape = ["Pore shape", "Форма пор"],
    MaterialEmbossCracks = ["Cracks", "Трещины"],
    MaterialEmbossCrackLength = ["Crack length", "Длина трещин"],
    MaterialEmbossCrackWidth = ["Crack width", "Ширина трещин"],
    MaterialEmbossCrackDepth = ["Crack depth", "Глубина трещин"],
    MaterialEmbossRoughNoise = ["Roughness noise", "Шум шероховатости"],
    MaterialDragHint = ["Drag onto a workspace folder to move it", "Перетащите на папку рабочей области, чтобы переместить"],
    MaterialColorPicker = ["Choose colour", "Выбрать цвет"],
    MaterialFolderPicker = ["Move to folder…", "Переместить в папку…"],
    MaterialFolderNone = ["No folder", "Без папки"],
    MaterialFolderNew = ["New folder…", "Новая папка…"],
    MaterialFolderInvalid = [
        "A folder is names separated by / without empty parts, at most 60 characters.",
        "Папка — это имена через / без пустых частей, не длиннее 60 символов."
    ],
    MaterialAssign = ["Assign to object", "Назначить объекту"],
    MaterialAssignHint = [
        "Click a panel or object in the viewport to assign this material. Esc cancels.",
        "Щёлкните панель или объект во вьюпорте, чтобы назначить этот материал. Esc — отмена."
    ],
    MaterialAssignCancelHint = [
        "Cancel assigning and return to the material window.",
        "Отменить назначение и вернуться к окну материалов."
    ],
    MaterialAssignArmed = [
        "Assign «{}»: click a panel or object in the viewport · Esc cancels",
        "Назначить «{}»: щёлкните панель или объект во вьюпорте · Esc — отмена"
    ],
    MaterialAssignDone = ["Assigned «{}» to {}.", "Материал «{}» назначен: {}."],
    MaterialAssignNoNode = [
        "Click a panel or object in the viewport.",
        "Щёлкните панель или объект во вьюпорте."
    ],
    MaterialAssignUnsupported = [
        "This node cannot wear a material; click a panel or object.",
        "Этой ноде нельзя назначить материал; щёлкните панель или объект."
    ],
    MaterialAssignInstance = [
        "A catalogue instance wears the materials its model states; click a panel or object.",
        "Каталожный экземпляр носит материалы своей модели; щёлкните панель или объект."
    ],
    MaterialAssignMissing = [
        "The selected material is no longer in the library.",
        "Выбранного материала больше нет в библиотеке."
    ],
    MaterialsTabProcedural = ["Procedural maps", "Процедурные карты"],
    MaterialsTextureRoleAll = ["All", "Все"],
    MaterialsTextureRoleBase = ["Base", "Основные"],
    MaterialsTextureRoleNormal = ["Normal maps", "Карты нормалей"],
    MaterialsTextureRoleMask = ["Masks", "Маски"],
    MaterialsTextureRoleUnused = ["Unused", "Без применения"],
    MaterialsProceduralSearch = ["Search procedural maps", "Поиск процедурных карт"],
    MaterialsProceduralCount = ["{} maps", "Карт: {}"],
    MaterialsProceduralCountOne = ["{} map", "Карт: {}"],
    MaterialsTexturesSearch = ["Search textures", "Поиск текстур"],
    MaterialsProceduralBuiltin = ["Built-in structures", "Встроенные структуры"],
    MaterialsProceduralWorkspace = ["Workspace maps", "Карты рабочей области"],
    MaterialsProceduralEmpty = [
        "No saved procedural map yet. Tick Emboss on a material and choose Save as map…",
        "Сохранённых процедурных карт пока нет. Включите «Тиснение» у материала и нажмите «Сохранить как карту…»."
    ],
    MaterialsProceduralUse = ["Use on material", "Применить к материалу"],
    MaterialsProceduralUseHint = [
        "Load this relief into the selected material's Emboss draft",
        "Загрузить этот рельеф в черновик «Тиснение» выбранного материала"
    ],
    MaterialsProceduralNoMaterial = [
        "Select a material to load this relief into its Emboss draft",
        "Выберите материал, чтобы загрузить рельеф в его черновик «Тиснение»"
    ],
    MaterialsProceduralDelete = ["Delete map", "Удалить карту"],
    MaterialsProceduralDeleteHint = [
        "Remove this saved map from the workspace library; materials keep their copy",
        "Удалить сохранённую карту из библиотеки рабочей области; материалы сохраняют свою копию"
    ],
    MaterialEmbossVariation = ["Variation", "Вариант узора"],
    MaterialEmbossVariationOption = ["Option {}", "Вариант {}"],
    MaterialEmbossVariationsHint = [
        "Choose a visual variation of this relief; the generator code stays hidden",
        "Выберите видимый вариант рельефа; код генератора остаётся скрытым"
    ],
    MaterialEmbossSave = ["Save as map…", "Сохранить как карту…"],
    MaterialEmbossSaveHint = [
        "Store this relief as a named map in the workspace procedural gallery",
        "Сохранить этот рельеф как именованную карту в галерее процедурных карт"
    ],
    MaterialEmbossMapName = ["Map name", "Название карты"],
    MaterialEmbossMapNameHint = ["Name the saved relief", "Название сохраняемого рельефа"],
    MaterialEmbossPreview = ["Relief preview", "Просмотр рельефа"],
    MaterialEmbossSaveConfirm = ["Save map", "Сохранить карту"],
    MaterialSheen = ["Sheen", "Ворс"],
    MaterialSheenRoughness = ["Sheen roughness", "Шероховатость ворса"],
    MaterialSheenTint = ["Sheen tint", "Оттенок ворса"],
    MaterialSubsurface = ["Subsurface", "Подповерхностное рассеяние"],
    MaterialSubsurfaceHint = [
        "Share of the base whose diffuse light scatters under the surface instead of at it",
        "Доля основы, диффузный свет которой рассеивается под поверхностью, а не на ней"
    ],
    MaterialSubsurfaceRadius = ["Subsurface radius", "Глубина рассеяния"],
    MaterialSubsurfaceRadiusHint = [
        "Mean depth light travels inside the base; raise Subsurface above zero to edit it",
        "Средняя глубина хода света внутри основы; увеличьте «Подповерхностное рассеяние» выше нуля, чтобы изменить её"
    ],
    MaterialAnisotropy = ["Anisotropy", "Анизотропия"],
    MaterialAnisotropyHint = [
        "Stretches the GGX metal highlight along the board's grain direction, 0 to 1",
        "Растягивает блик GGX-металла вдоль направления волокон доски, от 0 до 1"
    ],
    MaterialDispersion = ["Dispersion", "Дисперсия"],
    MaterialDispersionHint = [
        "Per-channel index offset of a glass base; raise Transmission above zero to edit it",
        "Разброс показателя преломления стекла по каналам; увеличьте «Пропускание» выше нуля, чтобы изменить его"
    ],
    MaterialDispersionUnit = ["n", "n"],
    MaterialCoatAnisotropy = ["Coat anisotropy", "Анизотропия покрытия"],
    MaterialCoatAnisotropyHint = [
        "Stretches the coat's GGX highlight along the board's grain direction, 0 to 1",
        "Растягивает блик GGX-покрытия вдоль направления волокон доски, от 0 до 1"
    ],
    MaterialBump = ["Bump", "Рельеф"],
    MaterialBumpHint = [
        "Height relief read from the decor picture's brightness",
        "Рельеф по яркости картинки декора"
    ],
    MaterialNormalMap = ["Normal map", "Карта нормалей"],
    MaterialNormalWidth = ["Tile width", "Ширина плитки"],
    MaterialNormalHeight = ["Tile height", "Высота плитки"],
    MaterialNormalPicture = ["Normal map…", "Карта нормалей…"],
    MaterialNormalNone = ["No normal map", "Без карты нормалей"],
    MaterialNormalStrength = ["Normal strength", "Сила карты нормалей"],
    MaterialNormalClear = ["Clear", "Убрать"],
    MaterialDecor = ["Decor", "Декор"],
    MaterialPicture = ["Picture…", "Картинка…"],
    MaterialPictureNone = ["No picture: the colour alone", "Без картинки: только цвет"],
    MaterialCovers = ["Tile width", "Ширина плитки"],
    MaterialTileHeight = ["Tile height", "Высота плитки"],
    MaterialOffset = ["Offset", "Смещение"],
    MaterialOffsetX = ["Offset X", "Смещение X"],
    MaterialOffsetY = ["Offset Y", "Смещение Y"],
    MaterialProjection = ["Projection", "Проекция"],
    MaterialProjectionPlanar = ["Planar", "Плоская"],
    MaterialProjectionBox = ["Box", "Куб"],
    MaterialTileHint = [
        "Physical size of one picture tile on the board, in millimetres",
        "Физический размер одной картинки на доске, в миллиметрах"
    ],
    MaterialTurns = ["Turn", "Поворот"],
    MaterialGrainAngle = ["Grain angle", "Угол волокна"],
    MaterialGrainAngleHint = [
        "Continuous grain direction in degrees: 0 along the board length, 90 across its width, any value up to 360",
        "Непрерывное направление волокна в градусах: 0 — вдоль длины доски, 90 — поперёк ширины, любое значение до 360"
    ],
    MaterialTurn = ["{}°", "{}°"],
    MaterialFibre = ["Fibre axis", "Ось волокна"],
    MaterialFibreWidth = ["Width", "Ширина"],
    MaterialFibreHeight = ["Height", "Высота"],
    MaterialFibreHint = [
        "Which axis of the picture the board's grain runs along",
        "По какой оси рисунка идёт волокно доски"
    ],
    MaterialWeight = ["Weight", "Вес"],
    MaterialGloss = ["Gloss", "Глянец"],
    MaterialCoatIor = ["Coat IOR", "IOR покрытия"],
    MaterialCoatTint = ["Coat tint", "Оттенок покрытия"],
    MaterialsPreview = ["3D preview", "Объёмный предпросмотр"],
    MaterialsPreviewHint = [
        "Sphere, cube and plane traced with the draft material",
        "Шар, куб и плоскость, отрисованные черновиком материала"
    ],
    MaterialNamedBy = ["Named by {}", "Называют: {}"],
    MaterialMatching = ["{} · {}", "{} · {}"],
    MaterialNamedByNone = ["No object names it", "Ни один объект не называет его"],
    MaterialMissing = [
        "Material {} is gone and objects still name it: they are drawn with the default material.",
        "Материала {} нет, но объекты его называют: они нарисованы материалом по умолчанию."
    ],
    MaterialMissingCreate = [
        "Make a record under that number",
        "Создать запись с этим номером"
    ],
    MaterialShowNoSelector = [
        "Name a material by id or exact name.",
        "Укажите материал по номеру или точному имени."
    ],
    MaterialShowMissingId = [
        "No material with id {} is in the library.",
        "В библиотеке нет материала с номером {}."
    ],
    MaterialShowMissingName = [
        "No material is named \"{}\" in the library.",
        "В библиотеке нет материала с именем «{}»."
    ],
    MaterialShowAmbiguousName = [
        "More than one material is named \"{}\" (ids {}); name the material by id.",
        "Несколько материалов называются «{}» (номера {}); укажите материал по номеру."
    ],
    ChoosePictureTitle = ["Choose a decor picture", "Выбрать картинку декора"],

    // ── Home ────────────────────────────────────────────────────────────────
    HomeClose = ["Close  (Esc)", "Закрыть  (Esc)"],
    HomeStartScene = ["Start a scene", "Начните сцену"],
    HomeNewScene = ["New scene", "Новая сцена"],
    HomeOpenScene = ["Open scene…", "Открыть сцену…"],
    HomeRecentFiles = ["Recent files", "Недавние файлы"],
    HomeNoScene = ["No scene opened yet.", "Пока нет открытых сцен."],
    HomeEmptyTemplate = ["Empty template", "Пустой шаблон"],
    HomeEmptyTemplateHint = [
        "A fresh scene with the default catalogue and nothing else.",
        "Новая сцена со стандартным каталогом и больше ничем."
    ],
    HomeUseTemplate = ["Use template", "Взять шаблон"],
    HomeUnnamed = ["(unnamed)", "(без имени)"],

    // ── Opening a scene ─────────────────────────────────────────────────────
    OpeningScene = ["Opening scene", "Открытие сцены"],
    OpeningReading = ["Reading bytes", "Чтение байтов"],
    OpeningDecoding = ["Decoding scene", "Разбор сцены"],
    OpeningPreparing = ["Preparing scene", "Подготовка сцены"],
    OpeningFailed = ["The scene could not be opened", "Сцену не удалось открыть"],
    OpeningClose = ["Close  (Esc)", "Закрыть  (Esc)"],

    // ── Command palette ─────────────────────────────────────────────────────
    PaletteHeading = ["Commands", "Команды"],
    PaletteSearch = ["Search commands…", "Поиск команд…"],
    PaletteNoMatch = ["No command matches that search.", "Ни одна команда не подходит под запрос."],
    PaletteCountOne = ["{} command", "{} команда"],
    PaletteCountFew = ["{} commands", "{} команды"],
    PaletteCountMany = ["{} commands", "{} команд"],
    PaletteUnknownCommand = ["Unknown command `{}`.", "Неизвестная команда `{}`."],
    PaletteNotAllowed = ["The current selection does not allow this.", "Текущее выделение не позволяет это."],
    PaletteNeedsSelection = ["Needs a selection.", "Нужно выделение."],
    PaletteNeedsNewName = [
        "Needs a new name; rename the node in the inspector.",
        "Нужно новое имя; переименуйте узел в инспекторе."
    ],
    PaletteNeedsMaterial = [
        "Needs a material; choose it on the node's card in the inspector.",
        "Нужен материал; выберите его в карточке узла в инспекторе."
    ],
    PaletteNeedsTwoNodes = ["Needs two or more selected nodes.", "Нужно два или больше выделенных узла."],
    PaletteNeedsCamera = ["Needs a selected camera.", "Нужна выделенная камера."],
    PaletteAddPanelMaterial = [
        "Add a panel material to the catalogue first.",
        "Сначала добавьте материал панели в каталог."
    ],
    GeneratedGroup = ["Group", "Группа"],

    // ── Drawing tools ───────────────────────────────────────────────────────
    ToolLine = ["Line", "Линия"],
    ToolPolyline = ["Polyline", "Полилиния"],
    ToolArc = ["Arc", "Дуга"],
    ToolArcFromCentre = ["Arc from centre", "Дуга от центра"],
    ToolRectangle = ["Rectangle", "Прямоугольник"],
    ToolRectangleFromCentre = ["Rectangle from centre", "Прямоуг.центр"],
    ToolRectangleFromCentreDirected = ["Directed rectangle", "Прямоуг.ось"],
    ToolCircle = ["Circle", "Окружность"],
    ToolCircleThreePoints = ["Circle through 3 points", "Окружн.3 точки"],
    ToolRegularPolygon = ["Polygon", "Многоугольник"],
    DrawingName = ["{} drawing", "{} — эскиз"],
    PolylineStripLabel = [
        "Polyline · RMB line/arc · Alt ignores snaps",
        "Полилиния · ПКМ линия/дуга · Alt игнорирует привязки"
    ],
    DraftSegmentLine = ["Straight segment", "Прямой сегмент"],
    DraftSegmentArc = ["Arc segment", "Дуговой сегмент"],
    DraftSegmentCurrent = ["The next segment is already this kind", "Следующий сегмент уже такой"],
    DraftFinish = ["Finish the drawing", "Завершить эскиз"],
    DraftNeedsTwo = ["A drawing needs two segments to finish", "Чтобы завершить эскиз, нужно два сегмента"],

    // ── Ribbon ──────────────────────────────────────────────────────────────
    RibbonFurniture = ["Furniture", "Мебель"],
    RibbonHardware = ["Hardware", "Фурнитура"],
    RibbonModel = ["Model", "Модель"],
    RibbonSketch = ["Sketch", "Эскиз"],
    RibbonScene = ["Scene", "Сцена"],
    RibbonView = ["View", "Вид"],

    // The ribbon's groups, in the order the map draws them (U68).
    GroupCreate = ["Create", "Создать"],
    GroupModify = ["Modify", "Изменить"],
    GroupConstruction = ["Construction", "Опорные"],
    GroupDimensions = ["Dimensions", "Размеры"],
    GroupMeasure = ["Measure", "Измерение"],
    GroupBooleans = ["Booleans", "Булевы"],
    GroupContourBooleans = ["Contours", "Контуры"],
    ContourBooleanBodiesOnModel = [
        "A body is cut by the Model tab's booleans",
        "Тело режется булевыми операциями вкладки «Модель»"
    ],
    GroupDraft = ["Draft", "Черновик"],
    GroupPrimitives = ["Primitives", "Примитивы"],
    GroupFaces = ["Faces", "Грани"],
    GroupBodies = ["Bodies", "Тела"],
    GroupProduct = ["Product", "Изделие"],
    GroupPanels = ["Panels", "Панели"],
    GroupMachining = ["Machining", "Обработка"],
    GroupFasteners = ["Fasteners", "Крепёж"],
    GroupHardware = ["Hardware", "Фурнитура"],
    GroupChecks = ["Checks", "Проверка"],
    FillNeedsProduct = ["Open a product first", "Сначала откройте изделие"],
    FillNeedsMaterial = ["Add a panel material first", "Сначала добавьте материал панели"],
    FillNeedsFillTrait = ["This class does not fill a void", "Этот класс не заполняет пустоту"],
    PanelContourDraw = ["{}: click the outline, then close the ring", "{}: наметьте контур, затем замкните его"],
    PanelContourOpen = ["A panel is cut from a closed outline", "Панель вырезается по замкнутому контуру"],
    PanelContourUnusable = ["This outline is not a usable panel shape", "Этот контур не годится для панели"],
    ToolMethodName = ["{}: {}", "{}: {}"],
    FillMethodFit = ["Rectangle", "Прямоугольник"],
    FillMethodShape = ["Niche shape", "По форме ниши"],
    FillSpreadEven = ["Evenly", "Равномерно"],
    FillFinish = ["Finish", "Закончить"],
    PanelMethodFillNiche = ["Fill in the niche", "Заполнить нишу"],
    PanelMethodRectangle = ["Rectangle", "Прямоугольник"],
    PanelPointsThree = ["Three points", "Три точки"],
    PanelPointsMany = ["Any number of points", "Любое число точек"],
    PanelPointsBent = ["By ends", "По торцам"],
    PanelPointsNoBulge = ["The bulge point lies on the chord", "Точка прогиба лежит на хорде"],
    PanelPointsFromPlane = ["From the plane", "По плоскости"],
    PanelPointsCollinear = [
        "The first three points lie on one line, so they span no plane",
        "Первые три точки лежат на одной прямой — плоскость не задана"
    ],
    PanelPointsDuplicate = ["That point is the one before it", "Эта точка совпадает с предыдущей"],
    PanelPointsNeedThree = ["A board needs three points", "Для панели нужны три точки"],
    PanelPointsComplete = ["This board is already built", "Эта панель уже построена"],
    PanelPointsFull = ["A ring holds no more points", "Больше точек в контур не входит"],
    PanelPointsUnusable = ["These points make no usable board", "Из этих точек панель не получится"],
    CmdSetPanelBuild = ["Build the part another way", "Собрать деталь иначе"],
    GroupObjects = ["Objects", "Объекты"],
    GroupViews = ["Views", "Виды"],
    GroupMaterials = ["Materials", "Материалы"],
    GroupProjection = ["Projection", "Проекция"],
    GroupDisplay = ["Display", "Отображение"],
    GroupLayout = ["Layout", "Раскладка"],
    GroupNavigation = ["Navigation", "Навигация"],
    GroupSnaps = ["Snaps", "Привязки"],

    // The ribbon's tools (U68); a planned row is named here before its command exists.
    ToolProductFrame = ["Product frame", "Каркас изделия"],
    ToolProductFrameDraw = ["Frame by drawing", "Каркас по чертежу"],
    ToolProductFrameContour = ["Frame from contour", "Каркас по контуру"],
    ToolPanel = ["Panel", "Панель"],
    ToolPost = ["Post", "Стойка"],
    ToolVoid = ["Niche", "Ниша"],
    ToolShelf = ["Shelf", "Полка"],
    ToolWall = ["Wall", "Стенка"],
    ToolContourPanel = ["Panel from contour", "Панель по контуру"],
    ToolPanelPoints = ["Panel by points", "Панель по точкам"],
    ToolAssembly = ["Assembly", "Сборка"],
    ToolGroupNode = ["Group", "Группа"],
    ToolCamera = ["Camera", "Камера"],
    ToolLight = ["Light", "Свет"],
    ToolNamedView = ["Named view", "Именованный вид"],
    ToolStandardView = ["Standard view", "Стандартный вид"],
    ToolMaterialCatalogue = ["Material catalogue", "Каталог материалов"],
    ToolAssignMaterial = ["Assign material", "Назначить материал"],
    ToolFrameAll = ["Frame all", "Показать всё"],
    ToolProjection = ["Projection", "Проекция"],
    ToolStyle = ["Display style", "Стиль отображения"],
    ToolContours = ["Contours", "Контуры"],
    ToolShadows = ["Shadows", "Тени"],
    ToolDecorGrid = ["Tiling grid", "Сетка декора"],
    ToolSection = ["Section", "Сечение"],
    ToolLayoutOne = ["One view", "Один вид"],
    ToolLayoutTwo = ["Two views", "Два вида"],
    ToolLayoutFour = ["Four views", "Четыре вида"],
    ToolMaximize = ["Maximize the view", "Развернуть вид"],
    ToolOrbit = ["Orbit", "Орбита"],
    ToolPan = ["Pan", "Панорама"],
    ToolZoom = ["Zoom", "Масштаб"],
    SwitchProjection = ["Switch the projection", "Переключить проекцию"],
    ToolOrthographic = ["Orthographic", "Ортогональная"],
    ToolPerspective = ["Perspective", "Перспективная"],
    ToolProfile = ["Profile", "Профиль"],
    ToolExtrude = ["Extrude", "Выдавить"],
    ToolRevolve = ["Revolve", "Вращение"],
    ToolLoft = ["Loft", "По сечениям"],
    ToolSweep = ["Sweep", "По траектории"],
    ToolBox = ["Box", "Блок"],
    ToolCylinder = ["Cylinder", "Цилиндр"],
    ToolSphere = ["Sphere", "Сфера"],
    ToolCentreRadius = ["Centre and radius", "Центр и радиус"],
    ToolCentreDiameter = ["Centre and diameter", "Центр и диаметр"],
    ToolThreePoints = ["Through 3 points", "Через 3 точки"],
    ToolCone = ["Cone", "Конус"],
    ToolPyramid = ["Pyramid", "Пирамида"],
    ToolUnion = ["Union", "Объединить"],
    ToolSubtract = ["Subtract", "Вычесть"],
    ToolIntersect = ["Intersect", "Пересечение"],
    BooleanNeedsBody = [
        "A body boolean needs two constructive bodies: pick the target, then its tool.",
        "Булева операция над телами требует два конструктивных тела: укажите целевое, затем инструмент."
    ],
    BooleanNeedsRing = [
        "Select a closed contour first: the boolean is born in its frame",
        "Сначала выделите замкнутый контур: в его системе координат родится результат"
    ],
    BooleanPick = ["Contours picked: {}", "Выбрано контуров: {}"],
    BooleanPickBody = ["Bodies picked: {}", "Выбрано тел: {}"],
    BooleanBase = ["Base: {}", "База: {}"],
    BooleanStepRing = [
        "Pick a second contour for the boolean, or Esc to cancel",
        "Выберите второй контур для булевой операции или Esc, чтобы отменить"
    ],
    BooleanStepBody = [
        "Pick the tool body for the boolean, or Esc to cancel",
        "Выберите тело-инструмент для булевой операции или Esc, чтобы отменить"
    ],
    BooleanNotBuilt = [
        "The boolean could not be built from these operands",
        "Булеву операцию из этих операндов построить не удалось"
    ],
    ToolFillet = ["Fillet", "Скругление"],
    ToolChamfer = ["Chamfer", "Фаска"],
    ToolShell = ["Shell", "Оболочка"],
    ToolOffsetFace = ["Offset face", "Сместить грань"],
    ToolDeleteFace = ["Delete face", "Удалить грань"],
    ToolJoin = ["Join", "Соединить"],
    ToolSplit = ["Split", "Разделить"],
    ToolScale = ["Scale", "Масштаб"],
    ToolMirror = ["Mirror", "Зеркало"],
    ToolTrim = ["Trim", "Обрезать"],
    ToolExtend = ["Extend", "Удлинить"],
    ToolOffset = ["Offset", "Сместить"],
    ToolBreak = ["Break", "Разорвать"],
    ToolConstructionHorizontal = ["Horizontal reference", "Опорная горизонталь"],
    ToolConstructionVertical = ["Vertical reference", "Опорная вертикаль"],
    ToolConstructionParallel = ["Parallel reference", "Опорная параллель"],
    ToolConstructionAngle = ["Angled reference", "Опорная под углом"],
    ToolDimensionLinear = ["Linear dimension", "Линейный размер"],
    ToolDimensionAngular = ["Angular dimension", "Угловой размер"],
    ToolDimensionRadius = ["Radial dimension", "Радиальный размер"],
    ToolMeasure = ["Measure", "Измерение"],
    ToolMeasureLength = ["Length", "Длина"],
    ToolDrill = ["Drill", "Сверление"],
    // The drill's card and its inspector list (K10, ADR 0272). The two bores are named by their role
    // — «основное» and «ответное» — and the derivation decides which panel each one lands in (U131,
    // ADR 0274).
    DrillingNearBore = ["Response bore", "Ответное отверстие"],
    DrillingFarBore = ["Main bore", "Основное отверстие"],
    DrillingNearDiameter = ["Response bore Ø", "Ответное Ø"],
    DrillingNearDepth = ["Response bore depth", "Глубина ответного"],
    DrillingFarDiameter = ["Main bore Ø", "Основное Ø"],
    DrillingFarDepth = ["Main bore depth", "Глубина основного"],
    BoreAbsent = ["None", "Нет"],
    BoreBlind = ["Blind", "Глухое"],
    BoreThrough = ["Through", "Сквозное"],
    DrillingHint = ["Click the hole's centre, then a point along its axis", "Укажите центр отверстия, затем точку на его оси"],
    // The three steps the drill's draft can be in, and the keys each one takes (U133). The bar reads
    // them from the draft, so a step a person meets is never a step the bar forgot to name.
    DrillingStepMouth = [
        "Drill · click the mouth of the bore  ·  Ctrl for a free axis  ·  Esc drops",
        "Сверление · щёлкните начало отверстия  ·  Ctrl — свободная ось  ·  Esc отмена"
    ],
    DrillingStepAxis = [
        "Drill · click a point along the axis  ·  Shift locks the axis  ·  Alt ignores snaps  ·  Esc drops",
        "Сверление · щёлкните точку на оси  ·  Shift фиксирует ось  ·  Alt игнорирует привязки  ·  Esc отмена"
    ],
    DrillingStepFace = [
        "Drill · click to place the mouth  ·  R turns the bore round  ·  arrows slide it  ·  Esc drops",
        "Сверление · щёлкните, чтобы поставить начало  ·  R переворачивает  ·  стрелки сдвигают  ·  Esc отмена"
    ],
    DrillingNeedsLine = ["Select a drilling line, or draw one first", "Выберите линию сверловки или нарисуйте её"],
    DrillingNeedTwoPoints = ["A drilling needs a start and a point along its axis", "Сверловке нужны начало и точка на её оси"],
    DrillingNoBore = ["The drilling has no bore to make", "У сверловки нет ни одного отверстия"],
    DrillingUnusable = ["These numbers make no bore", "С этими числами отверстия не получится"],
    DrillingHoles = ["Drills", "Сверлит"],
    DrillingHoleThrough = ["{}: Ø{} mm, through", "{}: Ø{} мм, сквозное"],
    DrillingHoleBlind = ["{}: Ø{} mm, {} mm deep", "{}: Ø{} мм, глубина {} мм"],
    DrillingHoleMissed = [
        "The axis crosses no panel any more; the segment drills nothing.",
        "Ось больше не пересекает ни одной панели; сверловка ничего не делает."
    ],
    ToolGroove = ["Groove", "Паз"],
    ToolEdgeband = ["Edge banding", "Кромка"],
    ToolHingeHole = ["Hinge hole", "Отверстие петли"],
    ToolConfirmat = ["Confirmat", "Конфирмат"],
    ToolCam = ["Cam lock", "Эксцентрик"],
    ToolDowel = ["Dowel", "Шкант"],
    ToolMinifix = ["Minifix", "Минификс"],
    ToolShelfPin = ["Shelf pin", "Полкодержатель"],
    ToolFitting = ["Fitting", "Фурнитура"],
    ToolHinge = ["Hinge", "Петля"],
    ToolRunner = ["Runner", "Направляющая"],
    ToolHandle = ["Handle", "Ручка"],
    ToolFoot = ["Foot", "Опора"],
    ToolCollisions = ["Collisions", "Пересечения"],
    ToolPartsList = ["Parts list", "Список деталей"],
    ToolCutList = ["Cut list", "Раскрой"],

    // The ribbon's variants: the input methods of one tool (U67).
    ToolCircleTangent = ["Tangent to two lines", "Касательно двух линий"],
    ToolArcThreePoints = ["Through 3 points", "По 3 точкам"],
    ToolLineAngle = ["By angle", "Под углом"],
    ToolPolygonEdge = ["By edge", "По ребру"],
    ToolOffsetDistance = ["By distance", "На расстояние"],
    ToolOffsetThrough = ["Through a point", "Через точку"],
    ToolFilletRadius = ["By radius", "По радиусу"],
    ToolFilletTwoLines = ["Two lines", "Две линии"],
    ToolChamferDistance = ["By distance", "На расстояние"],
    ToolChamferTwoLines = ["Two lines", "Две линии"],
    ToolDiameter = ["Diameter", "Диаметр"],
    ToolCircleCentreRadius = ["Centre and radius", "Центр и радиус"],
    ToolCircleCentreDiameter = ["Centre and diameter", "Центр и диаметр"],
    ToolArcStartEndRadius = ["Start, end and radius", "Начало, конец и радиус"],
    ToolRectangleFromCorner = ["From corner", "От угла"],
    ToolLineTwoPoints = ["Two points", "По двум точкам"],
    ToolPolygonRadius = ["By radius", "По радиусу"],
    ToolPolygonApothem = ["By apothem", "По апофеме"],
    ToolRectangleFromEdge = ["From edge", "От ребра"],
    PinMethod = ["Use this as the main method", "Сделать основным способом"],
    MethodPinned = ["The main method", "Основной способ"],
    ToolMethods = ["All methods", "Все способы"],

    FieldSides = ["Sides", "Стороны"],
    FieldSegments = ["Segments", "Сегменты"],
    FieldSize = ["Size", "Размер"],
    FieldHeight = ["Height", "Высота"],
    Close = ["Close", "Закрыть"],
    Cancel = ["Cancel", "Отмена"],
    DraftCloseHint = ["Close the draft into a ring", "Замкнуть черновик в кольцо"],
    DraftCloseNeedsTwo = ["A draft needs two segments to close", "Чтобы замкнуть черновик, нужно два сегмента"],
    DraftCancelHint = ["Cancel the draft", "Отменить черновик"],
    DraftNotRunning = ["No draft is running", "Черновик не запущен"],
    ExtrudeSelectPath = ["Select a closed path or a drawing first", "Сначала выберите замкнутый путь или контур"],
    ExtrudeSelectedPath = ["Extrude the selected path", "Выдавить выбранный путь"],
    ExtrudePathOpen = ["The selected path is open; close it first", "Выбранный путь разомкнут; сначала замкните его"],
    ExtrudeNotPath = ["The selected object is not a drawing", "Выбранный объект не является контуром"],
    ExtrudeSelectedDrawing = ["Extrude the selected drawing", "Выдавить выбранный контур"],
    ExtrudeSelectedArea = ["Pull an area of the selected drawing", "Вытянуть область выбранного контура"],
    AreaNeedsDrawing = ["Select a drawing of several rings first", "Сначала выберите контур из нескольких колец"],
    ExtrudeMethodWhole = ["The whole drawing", "Весь контур"],
    ExtrudeMethodArea = ["An area under the pointer", "Область под указателем"],
    AreaOutside = ["Point at an area of the drawing", "Укажите область на контуре"],
    AreaBodyName = ["{} area", "{} — область"],
    PrimitiveDrawBase = ["{}: draw its base on the work plane", "{}: начертите основание на рабочей плоскости"],
    PrimitiveDrawRound = ["{}: draw the round it is built around", "{}: начертите окружность, вокруг которой он строится"],
    BodyProfileOpen = ["A body is swept from a closed profile", "Тело выдавливается из замкнутого профиля"],
    FrameHeight = ["Frame height", "Высота каркаса"],

    // ── The catalogue application ─────────────────────────────────────────
    CatalogueTitle = ["Nomenclature catalogue", "Справочник номенклатуры"],
    CatalogueFolder = ["Folder", "Папка"],
    CatalogueReload = ["Reload", "Перечитать"],
    CatalogueNewItem = ["New item", "Новый предмет"],
    CatalogueSave = ["Save", "Сохранить"],
    CatalogueLibrary = ["Library", "Библиотека"],
    CatalogueRegistry = ["Registries", "Реестры"],
    CataloguePackages = ["Packages", "Пакеты"],
    CatalogueByFolder = ["By folder", "По папкам"],
    CatalogueByKind = ["By kind", "По видам"],
    CatalogueAllFolders = ["All records", "Все записи"],
    CatalogueAnyKind = ["All kinds", "Все виды"],
    CatalogueUnfiled = ["Unfiled", "Без папки"],
    CatalogueMatched = ["{} matched", "{} найдено"],
    CatalogueMatchedOf = ["{} of {} matched", "{} из {} найдено"],
    CatalogueNothingMatched = ["No record matches", "Ни одна запись не подходит"],
    CatalogueDirty = ["Unsaved changes", "Не сохранено"],
    CatalogueRevision = ["Revision {}", "Ревизия {}"],
    CatalogueRegistrySearch = ["Search registries", "Поиск по реестрам"],
    CatalogueRegistryMatched = ["{} of {} rows", "{} из {} строк"],
    CatalogueRegistryMain = ["Main", "Основное"],
    CatalogueRegistryTechnical = ["Technical", "Техническое"],
    CatalogueRegistryStandards = ["Workshop standards", "Стандарты мастерской"],
    CatalogueSearchNameHint = [
        "Latin letters, digits and dashes; unique among its kind",
        "Латиница, цифры и дефисы; уникально среди своего вида"
    ],
    CatalogueSearchNameInvalid = ["Use Latin letters, digits and dashes", "Используйте латиницу, цифры и дефисы"],
    CatalogueSearchNameTaken = ["Search name `{}` is already used by another row", "Имя для поиска `{}` уже занято другой строкой"],
    CatalogueAddFieldOption = ["Add field…", "Добавить поле…"],
    CatalogueAddGroupOption = ["Add group…", "Добавить группу…"],
    CatalogueAddValue = ["Add value", "Добавить значение"],
    CatalogueNoFields = ["No fields yet", "Полей пока нет"],
    CatalogueFromGroups = ["From groups: {}", "Из групп: {}"],
    CatalogueFieldGroupHint = [
        "Its fields are added to the kind when the catalogue loads",
        "Поля группы добавляются виду при загрузке справочника"
    ],
    CatalogueNoDefaultForType = ["No default value for this type", "Значения по умолчанию для этого типа нет"],
    CatalogueDefaultValue = ["Default value", "Значение по умолчанию"],
    CatalogueListOfValues = ["List of values", "Список значений"],
    CatalogueFieldNoParameters = ["No settings for this type", "Для этого типа настроек нет"],
    CatalogueTypeNameLength = ["Length", "Длина"],
    CatalogueTypeNameNumber = ["Number", "Число"],
    CatalogueTypeNameCount = ["Count", "Счёт"],
    CatalogueTypeNameText = ["Text", "Текст"],
    CatalogueTypeNameEnum = ["One of a list", "Одно из списка"],
    CatalogueTypeNameBool = ["Yes or no", "Да или нет"],
    CatalogueTypeNameMoney = ["Price", "Цена"],
    CatalogueTypeNameRef = ["Another record", "Другая запись"],
    CatalogueTypeNameRule = ["Rule", "Правило"],
    CatalogueTypeNameDate = ["Date", "Дата"],
    CatalogueTypeNameColor = ["Colour", "Цвет"],
    CatalogueTypeNameAsset = ["File in the package", "Файл в пакете"],
    CatalogueQuantityLength = ["Length", "Длина"],
    CatalogueQuantityArea = ["Area", "Площадь"],
    CatalogueQuantityVolume = ["Volume", "Объём"],
    CatalogueQuantityMass = ["Mass", "Масса"],
    CatalogueQuantityDensity = ["Density", "Плотность"],
    CatalogueQuantityAngle = ["Angle", "Угол"],
    CatalogueQuantityCount = ["Count", "Счёт"],
    CatalogueQuantityTime = ["Time", "Время"],
    CatalogueTraitSheet = ["Bought as a sheet", "Покупается листом"],
    CatalogueTraitLinear = ["Bought by length", "Покупается по длине"],
    CatalogueTraitPiece = ["Bought by the piece or set", "Покупается поштучно или наборами"],
    CatalogueTraitBanded = ["Can be edge-banded", "Можно кромить"],
    CatalogueTraitNestable = ["Nested from a sheet", "Раскраивается из листа"],
    CatalogueTraitConsumable = ["Consumable", "Расходник"],
    CatalogueTraitBought = ["Bought finished", "Покупается готовым"],
    CatalogueTraitShop = ["Made in the shop", "Изготавливается в цеху"],
    CatalogueTraitPriceSheet = ["Priced per sheet", "Цена за лист"],
    CatalogueTraitPriceMetre = ["Priced per metre", "Цена за метр"],
    CatalogueTraitPricePiece = ["Priced per piece", "Цена за штуку"],
    CatalogueTraitPriceSet = ["Priced per set", "Цена за набор"],
    CatalogueTraitExpandable = ["Can carry a part model", "Может нести модель детали"],
    CatalogueTraitSaw = ["Saw blade", "Пильный диск"],
    CatalogueTraitRouter = ["Router bit", "Фреза"],
    CatalogueTraitDrill = ["Drill", "Сверло"],
    CatalogueMinimumMm = ["Minimum, mm", "Минимум, мм"],
    CatalogueMaximumMm = ["Maximum, mm", "Максимум, мм"],
    CatalogueMinimum = ["Minimum", "Минимум"],
    CatalogueMaximum = ["Maximum", "Максимум"],
    CatalogueMaximumCount = ["Maximum count", "Максимум, шт."],
    CatalogueMaximumChars = ["Maximum characters", "Максимум символов"],
    CatalogueValues = ["Values", "Значения"],
    CatalogueUnit = ["Unit", "Единица"],
    CatalogueTopLevel = ["Top level", "Верхний уровень"],
    CatalogueUnknownField = ["Unknown field {}", "Неизвестное поле {}"],
    CatalogueAllFieldsAdded = ["All fields are already added", "Все поля уже добавлены"],
    CatalogueAllGroupsAdded = ["All groups are already added", "Все группы уже добавлены"],
    CatalogueNoWritablePackage = ["No writable package; connect a package of your own", "Нет пакета для записи; подключите собственный пакет"],
    CatalogueErrorNumber = ["Enter a whole number", "Введите целое число"],
    CatalogueErrorRange = ["Minimum must not exceed maximum", "Минимум не может быть больше максимума"],
    CatalogueErrorScale = ["Scale must be a whole number above zero", "Масштаб — целое число больше нуля"],
    CatalogueErrorDecimals = ["Decimals must be a whole number from 0 to 6", "Знаков после запятой — целое число от 0 до 6"],
    CatalogueErrorValues = ["Add at least one value", "Добавьте хотя бы одно значение"],
    CatalogueErrorDuplicateValue = ["Value `{}` is listed twice", "Значение `{}` указано дважды"],
    CatalogueErrorUnit = ["Choose a unit for the number", "Выберите единицу для числа"],
    CatalogueErrorUnitMissing = ["Unit `{}` is not in the registry", "Единицы `{}` нет в реестре"],
    CatalogueErrorParent = ["A folder cannot sit inside itself or its subfolder", "Папка не может быть внутри себя или своей подпапки"],
    CatalogueErrorEntriesEmpty = ["Add at least one field to the group", "Добавьте в группу хотя бы одно поле"],
    CatalogueErrorDuplicateField = ["Field `{}` is listed twice", "Поле `{}` уже есть в группе"],
    CatalogueErrorUnknownField = ["Field with number {} is not in the registry", "Поля с номером {} нет в реестре"],
    CatalogueErrorDefault = ["Default value does not fit this field's type", "Значение по умолчанию не подходит к типу поля"],
    CatalogueErrorUnknownGroup = ["Group `{}` is not in the registry", "Группы `{}` нет в реестре"],
    CatalogueErrorPriceTraits = ["A kind buys at one price unit; keep one price trait", "Вид покупается в одной единице; оставьте один признак цены"],
    CatalogueChooseUnit = ["Choose a unit", "Выберите единицу"],
    CatalogueMoveUp = ["Move up", "Выше"],
    CatalogueMoveDown = ["Move down", "Ниже"],
    CatalogueYes = ["Yes", "Да"],
    CatalogueNo = ["No", "Нет"],
    CatalogueFieldOne = ["{} field", "{} поле"],
    CatalogueFieldFew = ["{} fields", "{} поля"],
    CatalogueFieldMany = ["{} fields", "{} полей"],
    CatalogueGroupOne = ["{} group", "{} группа"],
    CatalogueGroupFew = ["{} groups", "{} группы"],
    CatalogueGroupMany = ["{} groups", "{} групп"],
    CatalogueRegistryNothingMatched = ["No registry row matches", "Ни одна строка реестра не подходит"],
    CatalogueDecor = ["Decor", "Декор"],
    CatalogueThickness = ["Thickness", "Толщина"],
    CataloguePrice = ["Price", "Цена"],
    CatalogueFilter = ["Filter", "Фильтр"],
    CatalogueName = ["Name", "Название"],
    CatalogueSlug = ["Search name", "Имя для поиска"],
    CatalogueKind = ["Kind", "Вид"],
    CatalogueIdentifier = ["Identifier", "Идентификатор"],
    CatalogueArchived = ["Archived", "Снят с производства"],
    CataloguePackage = ["Package", "Пакет"],
    CataloguePackageConnectedSection = ["Connected packages", "Подключённые пакеты"],
    CataloguePackageAvailable = ["Available packages", "Доступные пакеты"],
    CataloguePackageNoAvailable = ["No other package folder is available", "Других папок пакетов нет"],
    CataloguePackageVersion = ["version {}", "версия {}"],
    CataloguePackageRecords = ["{} records", "{} записей"],
    CataloguePackageRulesCount = ["{} rules", "{} правил"],
    CataloguePackageUpdated = ["updated —", "дата обновления —"],
    CataloguePackageConnect = ["Connect", "Подключить"],
    CataloguePackageDisconnect = ["Disconnect", "Отключить"],
    CataloguePackageOpenFolder = ["Open folder", "Открыть папку"],
    CataloguePackageConnected = ["Package `{}` connected", "Пакет `{}` подключён"],
    CataloguePackageDisconnected = ["Package `{}` disconnected; its folder stays", "Пакет `{}` отключён; папка осталась"],
    CatalogueConfirmDisconnect = [
        "Disconnect package `{}`? Its folder stays on disk.",
        "Отключить пакет `{}`? Папка останется на диске."
    ],
    CatalogueImportSetConfirm = [
        "Importing a hardware set installs a new package into the catalogue.",
        "Импорт набора фурнитуры установит новый пакет в справочник."
    ],
    CatalogueProperties = ["Fields", "Поля"],
    CataloguePickItem = ["Pick an item, or create one", "Выберите предмет или создайте новый"],
    CatalogueSaved = ["Saved, and the revision moved", "Сохранено, ревизия сменилась"],
    CatalogueNothingSaved = ["Nothing is saved yet", "Пока ничего не сохранено"],
    CatalogueRequired = ["Required", "Обязательное"],
    CatalogueReadOnly = ["read-only", "только чтение"],
    CatalogueEmpty = ["The catalogue carries no package", "В справочнике нет ни одного пакета"],
    CatalogueImportPrices = ["Import prices", "Импорт цен"],
    CatalogueImportSet = ["Import hardware set", "Импорт набора фурнитуры"],
    CatalogueSetTitle = ["Choose a hardware set folder", "Выберите папку набора фурнитуры"],
    CatalogueNoRegistry = ["The catalogue declares no kind", "В справочнике не объявлено ни одного вида"],
    CatalogueKinds = ["Kinds", "Виды"],
    CatalogueSets = ["Field groups", "Группы полей"],
    CatalogueUnits = ["Units", "Единицы"],
    CatalogueFolders = ["Folders", "Папки"],
    CatalogueRules = ["Rules", "Правила"],
    CatalogueNewRule = ["New rule", "Новое правило"],
    CatalogueSaveRule = ["Save rule", "Сохранить правило"],
    CataloguePickRule = ["Pick a rule below, or create one", "Выберите правило ниже или создайте новое"],
    CatalogueNoRule = ["No rule", "Нет правила"],
    CatalogueRuleFamily = ["Family", "Семейство"],
    CatalogueFamilyFastener = ["Fastener pattern", "Правило крепежа"],
    CatalogueFamilyHardware = ["Hardware table", "Таблица фурнитуры"],
    CatalogueRuleName = ["Rule", "Правило"],
    CatalogueRuleOwner = ["Owner", "Владелец"],
    CatalogueRuleStandard = ["The standard", "Стандарт"],
    CatalogueRuleOfItem = ["Item {}", "Предмет {}"],
    CatalogueRuleOfPrototype = ["Prototype {}", "Прототип {}"],
    CatalogueRuleAxes = ["Axes", "Оси"],
    CatalogueRuleFields = ["Result", "Результат"],
    CatalogueRuleAnswers = ["Answers", "Ответы"],
    CatalogueAddAxis = ["Add axis", "Добавить ось"],
    CatalogueAddField = ["Add field", "Добавить поле"],
    CatalogueRemove = ["Remove", "Убрать"],
    CatalogueAxis = ["Quantity", "Величина"],
    CatalogueAxisType = ["Read as", "Читается как"],
    CatalogueDomain = ["Answered by", "Задаётся"],
    CatalogueDomainValues = ["A list", "Списком"],
    CatalogueDomainSteps = ["A grid", "С шагом"],
    CatalogueDomainRange = ["A range", "Диапазоном"],
    CatalogueFrom = ["From", "От"],
    CatalogueTo = ["To", "До"],
    CatalogueStep = ["Step", "Шаг"],
    CatalogueValueList = ["Values, comma separated", "Значения через запятую"],
    CatalogueFieldType = ["Type", "Тип"],
    CatalogueTypeLength = ["Length", "Длина"],
    CatalogueTypeNumber = ["Number", "Число"],
    CatalogueTypeCount = ["Count", "Счёт"],
    CatalogueTypeSlug = ["Word", "Слово"],
    CatalogueTypeItem = ["Record", "Запись"],
    CatalogueTypePositions = ["Positions", "Позиции"],
    CataloguePatternPitch = ["Pitch", "Шаг"],
    CataloguePatternSetback = ["Setback", "Отступ"],
    CataloguePatternCorner = ["Corner", "До угла"],
    CataloguePatternFit = ["As many as fit", "Сколько влезет"],
    CataloguePatternFixed = ["A count", "По счёту"],
    CataloguePatternFromStart = ["From the near edge", "От ближнего края"],
    CataloguePatternFromEnds = ["One at each end", "По краям"],
    CatalogueRuleSaved = ["Rule saved, and the revision moved", "Правило сохранено, ревизия сменилась"],
    CatalogueRuleExists = ["A rule `{}` is already in the directory", "Правило `{}` уже есть в справочнике"],
    CatalogueRuleNotEditable = [
        "This table answers spans or a range, which the window does not edit",
        "Эта таблица отвечает интервалами или диапазоном — окно её не редактирует"
    ],
    CatalogueRuleTooLarge = ["The axes name {} answers; a table holds at most {}", "Оси задают {} ответов; в таблице не больше {}"],
    CatalogueStarterReadOnly = [
        "The starter package is read-only; connect a package of your own",
        "Стартовый пакет только для чтения; подключите собственный пакет"
    ],
    CataloguePackageReadOnly = [
        "Package `{}` is read-only; the directory marks it",
        "Пакет `{}` только для чтения; справочник его так отмечает"
    ],
    CatalogueNewKind = ["New kind", "Новый вид"],
    CatalogueNewSet = ["New set", "Новый набор"],
    CatalogueNewProperty = ["New property", "Новое свойство"],
    CatalogueNewUnit = ["New unit", "Новая единица"],
    CatalogueNewFolder = ["New folder", "Новая папка"],
    CatalogueSaveRegistry = ["Save row", "Сохранить строку"],
    CataloguePickRow = ["Pick a row below, or create one", "Выберите строку ниже или создайте новую"],
    CatalogueCode = ["Registry number", "Номер в реестре"],
    CatalogueLabel = ["Name", "Название"],
    CatalogueTraits = ["Behaviour", "Поведение"],
    CatalogueEntries = ["Fields in the group", "Поля группы"],
    CatalogueParent = ["Inside folder", "В папке"],
    CatalogueType = ["Type", "Тип"],
    CatalogueParams = ["Parameters", "Параметры"],
    CatalogueQuantity = ["Quantity", "Величина"],
    CatalogueScale = ["Base units per unit", "Базовых единиц в единице"],
    CatalogueDecimals = ["Decimal places", "Знаков после запятой"],
    CatalogueRegistrySaved = ["Registry saved, and the revision moved", "Реестр сохранён, ревизия сменилась"],
    CatalogueWhereToBuy = ["Where to buy", "Где купить"],
    CatalogueStockOnHand = ["On hand", "На складе"],
    CatalogueSupplierQuotes = ["Supplier quotes", "Цены поставщиков"],
    CatalogueAddQuote = ["Add quote", "Добавить котировку"],
    CatalogueAddStock = ["Add stock", "Добавить склад"],
    CatalogueOverlayEdit = ["Edit", "Изменить"],
    CatalogueOverlaySource = ["Source", "Источник"],
    CatalogueOverlayAmount = ["Amount", "Сумма"],
    CatalogueOverlayCurrency = ["Currency", "Валюта"],
    CatalogueOverlayDate = ["Date", "Дата"],
    CatalogueOverlayDateHint = ["YYYY-MM-DD", "ГГГГ-ММ-ДД"],
    CatalogueOverlayCount = ["Count", "Количество"],
    CatalogueOverlayListNote = [
        "Date and currency apply to every row of this source's list",
        "Дата и валюта относятся ко всему списку этого источника"
    ],
    CatalogueOverlayCsvNote = [
        "A new CSV import replaces this source's list",
        "Новый CSV-импорт заменит список этого источника"
    ],
    CataloguePreferredSource = ["Preferred source", "Предпочтительный источник"],
    CataloguePreferredNone = ["No preference", "Без предпочтения"],
    CataloguePreferredHint = [
        "Workshop preference; sorts suppliers on every record",
        "Настройка мастерской; задаёт порядок поставщиков во всех записях"
    ],
    CataloguePreferredBadge = ["Preferred", "Предпочтительный"],
    CataloguePreferredMissing = ["{} (not in this catalogue)", "{} (нет в этом справочнике)"],
    CatalogueNoQuotes = ["No supplier quotes; add one below", "Котировок поставщиков нет; добавьте ниже"],
    CatalogueNoStock = ["No stock counts; add one below", "Склада нет; добавьте ниже"],
    CatalogueNoSupplierSystems = ["This package declares no supplier systems", "В пакете не объявлено ни одной системы поставщиков"],
    CatalogueSaveRecordFirst = [
        "Save the record before changing its quotes or stock",
        "Сохраните запись, прежде чем менять котировки или склад"
    ],
    CatalogueQuoteSaved = ["Quote saved, and the revision moved", "Котировка сохранена, ревизия сменилась"],
    CatalogueStockSaved = ["Stock saved, and the revision moved", "Склад сохранён, ревизия сменилась"],
    CatalogueQuoteRemoved = ["Quote removed, and the revision moved", "Котировка удалена, ревизия сменилась"],
    CatalogueStockRemoved = ["Stock removed, and the revision moved", "Склад удалён, ревизия сменилась"],
    CatalogueConfirmRemoveQuote = ["Remove the quote from {} for `{}`?", "Удалить котировку {} для `{}`?"],
    CatalogueConfirmRemoveStock = ["Remove the stock count from {} for `{}`?", "Удалить остаток {} для `{}`?"],
    CatalogueOverlaySourceRequired = ["Choose a supplier system", "Выберите систему поставщика"],
    CatalogueOverlayDuplicate = [
        "{} already quotes this record in overlay `{}`",
        "{} уже цитирует эту запись в оверлее `{}`"
    ],
    CatalogueOverlayCurrencyInvalid = ["`{}` is not a usable ISO 4217 currency code", "`{}` не является кодом валюты ISO 4217"],
    CatalogueOverlayAmountInvalid = ["Enter an amount this currency can hold", "Укажите сумму, которую эта валюта может хранить"],
    CatalogueOverlayAmountPrecision = ["Too many decimal places for {}", "Слишком много знаков после запятой для {}"],
    CatalogueOverlayDateInvalid = ["`{}` is not a date; use YYYY-MM-DD", "`{}` не дата; используйте ГГГГ-ММ-ДД"],
    CatalogueOverlayCountInvalid = ["Enter a whole count from 0 up", "Укажите целое неотрицательное количество"],
    CatalogueModel = ["Model", "Модель"],
    CatalogueChooseModelFile = ["Choose a model file…", "Выбрать файл модели…"],
    CatalogueNoModel = ["No model attached", "Модель не прикреплена"],
    CatalogueModelLinked = ["linked", "связана"],
    CatalogueModelGone = ["the file is gone", "файл отсутствует"],
    CatalogueModelChanged = ["the file changed since its hash was written", "файл изменился после записи хеша"],
    CatalogueModelAttached = ["Model attached, and the revision moved", "Модель прикреплена, ревизия сменилась"],
    CatalogueQuotes = ["Quotes", "Цены поставщиков"],
    CatalogueNewSubfolder = ["New subfolder", "Новая подпапка"],
    CatalogueEditFolder = ["Rename or move", "Переименовать или переместить"],
    CatalogueDeleteFolder = ["Delete folder", "Удалить папку"],
    CatalogueFolderDeleted = ["Folder deleted, and the revision moved", "Папка удалена, ревизия сменилась"],
    CatalogueRecordFiled = ["Record filed, and the revision moved", "Запись перемещена, ревизия сменилась"],
    CatalogueSelected = ["{} selected", "{} выбрано"],
    CatalogueBulkApply = ["Apply to selected", "Применить к выбранным"],
    CatalogueBulkSaved = ["{} records written as one revision", "{} записей записано одной ревизией"],
    CatalogueArchiveSelected = ["Archive selected", "Снять с производства выбранные"],
    CatalogueConfirmArchive = [
        "Archive {} records? They leave the live list.",
        "Снять с производства {} записей? Они уйдут из активного списка."
    ],
    CatalogueConfirmValues = [
        "Write the changed fields into {} records?",
        "Записать изменённые поля в {} записей?"
    ],
    CatalogueConfirmDeleteFolder = ["Delete folder `{}`?", "Удалить папку `{}`?"],
    CatalogueUnsaved = ["Unsaved changes", "Несохранённые изменения"],
    CatalogueUnsavedGuard = [
        "Save or discard the changes to this record before you continue.",
        "Сохраните или отмените изменения этой записи, чтобы продолжить."
    ],
    CatalogueSaveAndContinue = ["Save and continue", "Сохранить и продолжить"],
    CatalogueDiscard = ["Discard changes", "Отменить изменения"],
    CatalogueConfirm = ["Confirm", "Подтвердить"],
    CatalogueAppearance = ["Render appearance", "Материал рендера"],
    CatalogueBase = ["Base", "Основа"],
    CatalogueFinish = ["Finish", "Отделка"],
    CatalogueNoFinish = ["No finish", "Без отделки"],
    CatalogueFinishNeedsBase = ["Choose a base material first", "Сначала выберите основу"],
    CatalogueSectionMain = ["Main", "Основное"],
    CatalogueSectionDimensions = ["Dimensions", "Размеры"],
    CatalogueSectionPrice = ["Price and purchase", "Цена и закупка"],
    CatalogueSectionRender = ["Render look", "Вид в рендере"],
    CatalogueSectionModel = ["Model", "Модель"],
    CatalogueSectionAdvanced = ["More", "Дополнительно"],
    CatalogueDecorForCut = ["Decor (for cutting)", "Декор (для раскроя)"],
    CatalogueArticle = ["Article", "Артикул"],
    CatalogueSheetSize = ["Sheet size", "Размер листа"],
    CatalogueDimensions = ["Dimensions", "Габариты"],
    CatalogueSize = ["Size", "Размер"],
    CatalogueSupplierStock = ["Supplier / stock", "Поставщик / склад"],
    CataloguePriceColumn = ["Price / unit", "Цена / ед."],
    CataloguePriceUnitSheet = ["sheet", "лист"],
    CataloguePriceUnitMetre = ["m", "м"],
    CataloguePriceUnitPiece = ["piece", "шт"],
    CataloguePriceUnitSet = ["set", "комплект"],
    CatalogueFieldRequired = ["{} ({}) is required", "Поле «{}» ({}) обязательно"],
    CatalogueFieldInvalid = ["{} ({}): {}", "Поле «{}» ({}): {}"],
    CatalogueNameRequired = ["Name is required", "Укажите название"],
    CatalogueRenderBaseMissing = [
        "Render base material {} is not in the library; choose another one.",
        "Основного материала {} нет в библиотеке; выберите другой."
    ],
    CatalogueRenderFinishMissing = [
        "Render finish material {} is not in the library; choose another one.",
        "Материала отделки {} нет в библиотеке; выберите другой."
    ],

    CatalogueChipAll = ["All", "Все"],
    CatalogueSectionTemplate = ["Template", "Шаблон"],
    CatalogueTemplate = ["Template", "Шаблон"],
    CatalogueTemplateNone = ["No template", "Без шаблона"],
    CatalogueTemplateApply = ["Apply", "Применить"],
    CatalogueTemplateSave = ["Save as template…", "Сохранить как шаблон…"],
    CatalogueTemplateName = ["Template name", "Название шаблона"],
    CatalogueTemplateHint = [
        "Fills empty fields from the template's defaults",
        "Заполняет пустые поля значениями шаблона по умолчанию"
    ],
    CatalogueTemplatePick = ["Choose a template", "Выберите шаблон"],
    CatalogueTemplateApplied = ["Applied {} fields; skipped {}", "Применено {} полей; пропущено {}"],
    CatalogueTemplateAppliedOverwrite = ["Applied {} fields", "Применено {} полей"],
    CatalogueTemplateOverwriteConfirm = [
        "The template fills {} fields and differs on {} filled fields.",
        "Шаблон заполнит {} полей и отличается от {} заполненных полей."
    ],
    CatalogueTemplateOverwrite = ["Overwrite and apply", "Перезаписать и применить"],
    CatalogueTemplateFillEmpty = ["Fill empty only", "Заполнить только пустые"],
    CatalogueTemplateSaved = ["Template `{}` saved, and the revision moved", "Шаблон `{}` сохранён, ревизия сменилась"],
    CatalogueTemplateExists = ["A template `{}` already exists", "Шаблон `{}` уже существует"],
    CatalogueTemplateNameRequired = ["Name the template", "Укажите название шаблона"],
    CatalogueTemplateEmpty = [
        "Fill at least one field before saving a template",
        "Заполните хотя бы одно поле перед сохранением шаблона"
    ],
    CatalogueMatrixQuote = ["Quote", "Цена"],
    CatalogueMatrixFreshness = ["Freshness", "Свежесть"],
    CatalogueMatrixEmpty = ["No quote or stock", "Нет котировки или остатка"],
    CatalogueEditQuote = ["Edit quote", "Изменить цену"],
    CatalogueRemoveQuote = ["Remove quote", "Удалить цену"],
    CatalogueEditStock = ["Edit stock", "Изменить остаток"],
    CatalogueRemoveStock = ["Remove stock", "Удалить остаток"],
    CatalogueModelDropHint = ["Drop a .z3l part here", "Перетащите сюда деталь .z3l"],
    CatalogueModelSaveFirst = ["Save the record first", "Сначала сохраните запись"],
    CatalogueDropOneFile = ["Drop one model file at a time", "Перетащите один файл модели"],
    CatalogueDropNoPath = [
        "The dropped item carries no file path; use Choose a model file…",
        "У перетащенного элемента нет пути к файлу; используйте «Выбрать файл модели…»"
    ],
    CatalogueDropWrongType = ["Drop a .z3l part file", "Перетащите файл детали .z3l"],
    CatalogueDropNotPart = ["The dropped file is not a part: {}", "Перетащенный файл не является деталью: {}"],
    CatalogueDropTarget = [
        "Drop the part on the Model block or the record list",
        "Перетащите деталь на блок «Модель» или список записей"
    ],
    CatalogueDropNeedsPart = [
        "This kind does not carry a part model",
        "Этот вид не хранит модель детали"
    ],

    // ── The words a package brings ────────────────────────────────────────
    // The starter rows are shipped with this build, so their words are ours; any other slug keeps
    // the label its package wrote (X140).
    KindSheetMaterial = ["Sheet material", "Листовой материал"],
    KindEdgeBanding = ["Edge banding", "Кромка"],
    KindChipboard = ["Chipboard", "ЛДСП"],
    KindMdf = ["MDF", "МДФ"],
    KindHdf = ["HDF", "ХДФ"],
    KindGlass = ["Glass", "Стекло"],
    KindProfile = ["Profile", "Профиль"],
    KindComponent = ["Component", "Комплектующая"],
    KindAssembly = ["Assembly", "Сборка"],
    KindFastener = ["Fastener", "Крепёж"],
    KindDrill = ["Drill", "Сверло"],
    KindSawBlade = ["Saw blade", "Пильный диск"],
    KindRouterBit = ["Router bit", "Фреза"],
    KindBar = ["Bar", "Штанга"],
    PropertyThickness = ["Thickness", "Толщина"],
    PropertyWidth = ["Width", "Ширина"],
    PropertyLength = ["Length", "Длина"],
    PropertyDepth = ["Depth", "Глубина"],
    PropertyDiameter = ["Diameter", "Диаметр"],
    PropertyKerf = ["Kerf", "Пропил"],
    PropertyCutMultiple = ["Cut multiple", "Кратность"],
    PropertyCuttingLength = ["Cutting length", "Длина реза"],
    PropertyPointAngle = ["Point angle", "Угол заточки"],
    PropertyLayoutRule = ["Layout rule", "Правило расстановки"],
    PropertyDecor = ["Decor", "Декор"],
    PropertySheetLength = ["Sheet length", "Длина листа"],
    PropertySheetWidth = ["Sheet width", "Ширина листа"],
    PropertyMadeOf = ["Made of", "Материал"],
    PropertyStockGroup = ["Stock group", "Складская группа"],
    PropertyPrice = ["Price", "Цена"],
    PropertyArticle = ["Article", "Артикул"],
    PropertyExtension = ["Extension", "Выкат"],
    PropertyDensity = ["Density", "Плотность"],
    PropertyTextured = ["Textured", "С текстурой"],
    PropertyEmission = ["Emission class", "Класс эмиссии"],
    TypeLength = ["length {}…{} mm", "длина {}…{} мм"],
    TypeCount = ["count to {}", "счёт до {}"],
    TypePrice = ["price", "цена"],
    TypeText = ["text to {} characters", "текст до {} символов"],
    TypeOneOf = ["one of {}", "одно из {}"],
    TypeAnotherItem = ["another item", "другой предмет"],
    TypeRule = ["one of the package's rules", "одно из правил пакета"],
    TypeDate = ["a date", "дата"],
    TypeColour = ["a colour", "цвет"],
    TypeNumber = ["number {}…{} {}", "число {}…{} {}"],
    TypeFlag = ["yes or no", "да или нет"],
    TypeFile = ["a file in the package", "файл в пакете"],
    TypeList = ["a list of {}", "список: {}"],
    PriceNoCurrency = ["no currency in this package", "в пакете нет валюты"],
    PriceFresh = ["{} days old", "возраст {} дней"],
    PriceStale = ["{} days old, past the {} day limit", "{} дней, больше предела в {} дней"],
    PriceExpired = ["Expired · {} days old (limit {})", "Истёк срок · {} дней (предел {})"],
    PriceUndated = ["no date", "даты нет"],
    PriceListTitle = ["Import a price list", "Импорт прайс-листа"],
    PriceListFiles = ["Price list (CSV)", "Прайс-лист (CSV)"],
    PriceListUnread = ["Cannot read the price list: {}", "Не удалось прочитать прайс-лист: {}"],
    PriceListRefused = ["No price was written: {}", "Ни одна цена не записана: {}"],

    // ── Display names ───────────────────────────────────────────────────────
    Axonometric = ["Axonometric", "Аксонометрия"],
    Front = ["Front", "Спереди"],
    Left = ["Left", "Слева"],
    Top = ["Top", "Сверху"],
    Right = ["Right", "Справа"],
    Bottom = ["Bottom", "Снизу"],
    ShadingEdgesCaption = ["Edges", "Рёбра"],
    ShadingShadedCaption = ["Shaded", "Заливка"],
    ShadingSimpleCaption = ["Simple", "Простой"],
    ShadingWireCaption = ["Wire", "Каркас"],
    ShadingHiddenCaption = ["Hidden", "Скрытые"],
    ShadingGhostCaption = ["Ghost", "Призрак"],
    ShadingShadedWithEdges = ["Shaded with edges", "Заливка с рёбрами"],
    ShadingShaded = ["Shaded", "Заливка"],
    ShadingSimple = ["Simple view", "Простой вид"],
    ShadingWireframe = ["Wireframe", "Каркас"],
    ShadingHiddenEdges = ["Shaded with hidden edges", "Заливка со скрытыми рёбрами"],
    ShadingTranslucent = ["Translucent", "Полупрозрачный"],

    // ── Workspace settings ──────────────────────────────────────────────────
    SettingsTitle = ["Settings", "Настройки"],
    Done = ["Done", "Готово"],
    SectionAppearance = ["Appearance", "Оформление"],
    SettingsGroupLook = ["Theme & palette", "Тема и палитра"],
    SettingsGroupInterface = ["Language & scale", "Язык и масштаб"],
    SettingsGroupView = ["View defaults", "Вид по умолчанию"],
    SettingsGroupGrid = ["Grid & snapping", "Сетка и привязки"],
    SectionViewport = ["Viewport", "Область просмотра"],
    SectionPanels = ["Panels", "Панели"],
    SectionFiles = ["File import", "Импорт файлов"],
    SectionScene = ["Scene", "Сцена"],
    SectionWorkshop = ["Workshop", "Мастерская"],
    SceneDefaultMaterials = ["New panel materials", "Материалы новых панелей"],
    SceneDefaultBoard = ["Board", "Плита"],
    SceneDefaultEdge = ["Edge band", "Кромка"],
    SceneDefaultFinish = ["Finish", "Отделка"],
    SceneDefaultNone = ["No default", "Нет по умолчанию"],
    SceneDefaultMissing = [
        "Record {} is no longer in the workshop catalogue; new panels fall back to the first board and bare edges.",
        "Записи {} больше нет в каталоге мастерской; новые панели получают первую плиту и кромки без ленты."
    ],
    SceneDefaultFinishMissing = [
        "Material {} is no longer in the render library; new panels use the placeholder tone.",
        "Материала {} больше нет в библиотеке рендера; новые панели получают условный цвет."
    ],
    SceneDefaultsHint = [
        "These defaults belong to the scene and apply only to panels created afterwards; existing panels keep their own materials.",
        "Эти умолчания принадлежат сцене и действуют только на созданные после панели; уже существующие панели сохраняют свои материалы."
    ],
    ResetSceneDefaults = ["Reset defaults", "Сбросить умолчания"],
    WeldTolerance = ["Weld tolerance", "Допуск сварки"],
    WeldToleranceHint = [
        "Corners of an imported model that lie this close to one another become one corner. A supplier's exporter rounds each facet on its own, so a file's shell can stay open by a few micrometres; the weld closes it before the body enters the document.",
        "Углы импортированной модели, которые лежат друг от друга не дальше этого, становятся одним углом. Экспортёр поставщика округляет каждую грань отдельно, поэтому оболочка файла может остаться разомкнутой на несколько микрометров; сварка закрывает её до того, как тело попадёт в документ."
    ],
    FilesHint = [
        "The tolerance is the workshop's answer, not the document's: a scene opened in another shop is read by that shop's number. Zero welds only the corners the file spelled identically.",
        "Допуск — ответ мастерской, а не документа: сцену, открытую в другой мастерской, читают её числом. Ноль сваривает только углы, записанные в файле одинаково."
    ],
    ResetFiles = ["Reset file import", "Сбросить импорт файлов"],
    WorkshopGaps = ["Gaps", "Зазоры"],
    WorkshopGapsHint = [
        "Clearances the workshop uses for shelves and fronts; each takes 0 to 100 mm.",
        "Зазоры мастерской для полок и фасадов; каждый — от 0 до 100 мм."
    ],
    WorkshopShelfGap = ["Shelf gap", "Зазор полки"],
    WorkshopShelfGapHint = [
        "The clearance on each side of a shelf in its opening, in millimetres (0 to 100 mm).",
        "Зазор с каждой стороны полки в проёме, в миллиметрах (от 0 до 100 мм)."
    ],
    WorkshopShelfLoose = ["Loose shelf margin", "Люфт полки"],
    WorkshopShelfLooseHint = [
        "How much narrower than nominal still counts as a loose shelf, in millimetres (0 to 100 mm).",
        "На сколько полка может быть уже номинала и всё ещё считаться свободной, в миллиметрах (от 0 до 100 мм)."
    ],
    WorkshopDoorGap = ["Front gap", "Зазор фасадов"],
    WorkshopDoorGapHint = [
        "The gap between two fronts and the reveal of a single front, in millimetres (0 to 100 mm).",
        "Зазор между двумя фасадами и нахлёст одиночного фасада, в миллиметрах (от 0 до 100 мм)."
    ],
    WorkshopDoorTolerance = ["Front gap tolerance", "Допуск зазора фасадов"],
    WorkshopDoorToleranceHint = [
        "How far a front gap or width may drift before a warning, in millimetres (0 to 100 mm).",
        "На сколько зазор или ширина фасада может отклониться до предупреждения, в миллиметрах (от 0 до 100 мм)."
    ],
    WorkshopRail = ["Hanging rail", "Штанга"],
    WorkshopRailHint = [
        "Where the hanging rail stands and how close a shelf may come; drop and tolerance take 0 to 100 mm, the drop up to 1000 mm.",
        "Где стоит штанга и как близко к ней может быть полка; зазор и допуск — до 100 мм, опускание — до 1000 мм."
    ],
    WorkshopRailDrop = ["Rail drop", "Опускание штанги"],
    WorkshopRailDropHint = [
        "How far the rail centre stands below the underside of the top, in millimetres (0 to 1000 mm).",
        "На сколько центр штанги ниже нижней кромки верха, в миллиметрах (от 0 до 1000 мм)."
    ],
    WorkshopRailTolerance = ["Rail drop tolerance", "Допуск опускания штанги"],
    WorkshopRailToleranceHint = [
        "How far the rail drop may drift before a warning, in millimetres (0 to 100 mm).",
        "На сколько опускание штанги может отклониться до предупреждения, в миллиметрах (от 0 до 100 мм)."
    ],
    WorkshopRailClearance = ["Rail-to-shelf clearance", "Зазор штанги до полки"],
    WorkshopRailClearanceHint = [
        "The least clear distance between the rail and a shelf, in millimetres (0 to 100 mm).",
        "Наименьшее свободное расстояние между штангой и полкой, в миллиметрах (от 0 до 100 мм)."
    ],
    WorkshopSheet = ["Sheet", "Лист"],
    WorkshopSheetHint = [
        "The sheet a part is cut from when no material names one, in millimetres (100 to 10000 mm).",
        "Лист для раскроя детали, когда материал его не задаёт, в миллиметрах (от 100 до 10000 мм)."
    ],
    WorkshopSheetLength = ["Sheet length", "Длина листа"],
    WorkshopSheetWidth = ["Sheet width", "Ширина листа"],
    WorkshopBoard = ["Board", "Плита"],
    WorkshopBoardHint = [
        "The board thickness skill cards use when their build binds a parameter to the workshop board standard.",
        "Толщина плиты, которую используют карточки навыков, когда сборка привязывает параметр к стандарту плиты мастерской."
    ],
    WorkshopBoardThickness = ["Board thickness", "Толщина плиты"],
    WorkshopBoardThicknessHint = [
        "Used by a prototype card that reads the workshop board standard, for example a drawer box.",
        "Используется карточкой прототипа, читающей стандарт плиты мастерской, например ящиком."
    ],
    WorkshopPresets = ["Drilling presets", "Наколки сверления"],
    WorkshopPresetsHint = [
        "{} drilling preset(s) are stored in standards.json with their tools and bores; edit them in the file.",
        "В standards.json хранится наколок сверления: {}; их инструменты и отверстия правятся в файле."
    ],
    WorkshopPresetsNone = ["No drilling presets are stored.", "Наколки сверления не заданы."],
    WorkshopFileHint = [
        "Changes are saved to standards.json beside the workspace settings and applied to every open scene at once; the scene file does not change.",
        "Изменения сохраняются в standards.json рядом с настройками рабочей области и сразу применяются ко всем открытым сценам; файл сцены не меняется."
    ],
    SectionShortcuts = ["Shortcuts", "Горячие клавиши"],
    SectionAssistant = ["Assistant", "Ассистент"],
    SectionAbout = ["About", "О программе"],
    AboutBuild = ["Build", "Сборка"],
    AboutBuildHint = [
        "Version, commit and scene file format of the running program.",
        "Версия, коммит и формат файла сцены запущенной программы."
    ],
    AttachChannel = ["Let a local agent reach this window", "Разрешить локальному агенту доступ к окну"],
    AgentCommand = ["Agent process", "Процесс агента"],
    AgentCommandHint = [
        "A command that speaks the Agent Client Protocol on its standard streams, for example `claude-code-acp`. The panel starts it for a message and it reaches this window through the channel above; leave it empty for no agent process.",
        "Команда, которая говорит на Agent Client Protocol через свои стандартные потоки, например `claude-code-acp`. Панель запускает её на сообщение, и до окна она достаёт через канал выше; пустое поле — без процесса агента."
    ],
    AssistantNoChannel = [
        "The local channel is switched off, so an agent process has no tools. Switch it on above.",
        "Локальный канал выключен, поэтому у процесса агента нет инструментов. Включите его выше."
    ],
    AttachChannelHint = [
        "An agent on this computer reaches the window through a token file in the settings folder, and the switch closes that door. Nothing is reachable from a network, and the token dies with the window.",
        "Агент на этом компьютере получает доступ к окну через файл с токеном в папке настроек, и выключатель закрывает эту дверь. Из сети окно недоступно, а токен живёт только пока открыто окно."
    ],
    Theme = ["Theme", "Тема"],
    ThemeDark = ["Dark", "Тёмная"],
    ThemeLight = ["Light", "Светлая"],
    ThemeSystem = ["System", "Системная"],
    Palette = ["Palette", "Палитра"],
    PaletteGraphiteCopper = ["Graphite · copper", "Графит · медь"],
    PaletteInkMagenta = ["Ink · magenta", "Чернила · маджента"],
    PaletteSlateViolet = ["Slate · violet", "Сланец · фиалка"],
    PaletteHint = [
        "A preset paints the whole window in both variants; the accent is the one colour you can replace.",
        "Палитра окрашивает всё окно в обоих вариантах; акцент — единственный цвет, который можно заменить."
    ],
    Accent = ["Accent", "Акцент"],
    AccentHint = [
        "One accent for the dark and the light window; Reset returns to the palette's own.",
        "Один акцент для тёмного и светлого окна; сброс возвращает акцент палитры."
    ],
    Language = ["Language", "Язык"],
    LanguageEnglish = ["English", "English"],
    LanguageRussian = ["Русский", "Русский"],
    ScaleHint = [
        "The scale applies to the whole window; icons are rasterised at the new pixel size.",
        "Масштаб применяется ко всему окну; значки растрируются в новом размере."
    ],
    DisplayStyle = ["Display style", "Стиль отображения"],
    OpeningView = ["Opening view", "Начальный вид"],
    RollRingStep = ["Roll ring step", "Шаг кольца крена"],
    RollRingStepHint = [
        "Degrees per step when the ring under the corner widget is turned by hand.",
        "Градусов за шаг при ручном повороте кольца под виджетом ориентации."
    ],
    GizmoHandleLength = ["Handle length", "Длина ручек"],
    GizmoHandleLengthHint = [
        "The screen length of the translate handles, in points; a small part stays readable.",
        "Длина ручек перемещения на экране в пунктах; маленькая деталь остаётся видна."
    ],
    GizmoRingRadius = ["Ring radius", "Радиус колец"],
    GizmoRingRadiusHint = [
        "The rotate ring radius as a percentage of the camera distance.",
        "Радиус колец поворота в процентах от расстояния до камеры."
    ],
    WorkCursor = ["Work cursor", "Рабочий курсор"],
    CursorSize = ["Cursor size", "Размер курсора"],
    CursorSizeHint = [
        "The side of the square the shell draws at the pointer, in points.",
        "Сторона квадрата, который оболочка рисует у указателя, в пунктах."
    ],
    CursorCrosshair = ["Draw a full crosshair", "Рисовать полное перекрестие"],
    CursorCrosshairHint = [
        "One hairline across the view in both directions, for lining up two boards.",
        "Одна тонкая линия через весь вид в обе стороны, чтобы выравнивать две доски."
    ],
    CursorHint = [
        "The scene hides the system arrow and draws this square; a gesture that has a cursor of its own keeps it.",
        "Сцена скрывает системную стрелку и рисует этот квадрат; жест со своим курсором сохраняет его."
    ],
    ShowFloorGrid = ["Show the floor grid", "Показывать сетку пола"],
    Snapping = ["Snapping", "Привязка"],
    SnapPlanes = ["Coordinate planes", "Координатные плоскости"],
    SnapPlanesHint = [
        "X = 0, Y = 0 and Z = 0 capture a dragged piece, the floor included; until a wall tool exists they stand in for the walls of a room.",
        "X = 0, Y = 0 и Z = 0 захватывают перетаскиваемую деталь, включая пол; пока нет инструмента стен, они заменяют стены комнаты."
    ],
    SnapFrames = ["Neighbouring frames", "Соседние корпуса"],
    SnapFramesHint = [
        "The virtual faces of the frames around the piece capture it, so two cabinets meet flush.",
        "Виртуальные грани окружающих корпусов захватывают деталь, поэтому два шкафа встают вплотную."
    ],
    SnapAll = ["All snaps", "Все привязки"],
    SnapAllHint = [
        "Turns every snap on, or every snap off: a pointer that fights the geometry gets the hand back in one click.",
        "Включает все привязки или выключает их разом: курсор, который спорит с геометрией, отдаёт руку одним нажатием."
    ],
    SnapMode = ["Snap mode", "Режим привязки"],
    SnapModeHint = [
        "How a snap reads a corner above the drawing plane: 2.5D takes its foot on the plane, 3D takes the point itself. The cell shows the reading in force; press to switch.",
        "Как привязка читает угол над плоскостью чертежа: 2.5D берёт его основание на плоскости, 3D — саму точку. Клетка показывает действующий режим; нажатие переключает."
    ],
    SnapModeSpace = ["3D — the point itself", "3D — сама точка"],
    SnapModeSpaceHint = [
        "A tool that draws on a plane captures only a point that lies in it, so a figure is never built from a place it cannot contain.",
        "Инструмент, который чертит на плоскости, захватывает только точку, лежащую в ней, поэтому фигура никогда не строится из места, которого не может содержать."
    ],
    SnapModeFoot = ["2.5D — the foot on the plane", "2.5D — основание на плоскости"],
    SnapModeFootHint = [
        "A corner anywhere captures, and the point is its foot on the drawing plane: a top view lines a board up with the shadow it casts.",
        "Захватывает угол из любого места, а точка — его основание на плоскости чертежа: вид сверху совмещает доску с её тенью."
    ],
    SnapVertex = ["Corner", "Угол"],
    SnapVertexHint = [
        "A corner of a panel, a body or a frame, and a point the drawing already has.",
        "Угол панели, тела или корпуса и уже поставленная точка чертежа."
    ],
    SnapIntersection = ["Crossing", "Пересечение"],
    SnapIntersectionHint = [
        "Where two edges cross as the drawing plane sees them.",
        "Место, где два ребра пересекаются в плоскости чертежа."
    ],
    SnapMidpoint = ["Middle", "Середина"],
    SnapMidpointHint = ["The middle of an edge.", "Середина ребра."],
    SnapCentre = ["Centre", "Центр"],
    SnapCentreHint = [
        "The centre of a face, a box, a primitive or a circle.",
        "Центр грани, коробки, тела или окружности."
    ],
    SnapPerpendicular = ["Perpendicular", "Перпендикуляр"],
    SnapPerpendicularHint = [
        "The foot of the perpendicular from the previous point onto an edge.",
        "Основание перпендикуляра из предыдущей точки на ребро."
    ],
    SnapTangent = ["Tangent", "Касание"],
    SnapTangentHint = [
        "Where a line from the previous point touches a circle in the drawing plane.",
        "Точка, где линия из предыдущей точки касается окружности в плоскости чертежа."
    ],
    SnapEdge = ["On an edge", "На ребре"],
    SnapEdgeHint = ["A point anywhere along an edge.", "Точка в любом месте ребра."],
    SnapFace = ["On a face", "На грани"],
    SnapFaceHint = [
        "The surface the pointer points at, as the ruler measures it.",
        "Поверхность, на которую указывает курсор, как её измеряет линейка."
    ],
    SnapAxis = ["World axes", "Мировые оси"],
    SnapAxisHint = [
        "A point on the world X, Y or Z axis, where the drawing plane holds it.",
        "Точка на мировой оси X, Y или Z там, где её держит плоскость чертежа."
    ],
    SnapGrid = ["Grid", "Сетка"],
    SnapGridHint = [
        "The drawing plane's 10 mm grid.",
        "Сетка плоскости чертежа с шагом 10 мм."
    ],
    SnapCaptured = ["Snap: {}", "Привязка: {}"],
    SnapCoarseCaptured = ["Snap: {} (visible places only)", "Привязка: {} (только видимые места)"],
    SnapCoarseHint = [
        "This body has more places than a snap answers in full: only the corners, edges and middles the eye can see capture, and the box it was baked with stands beside them.",
        "В этом теле больше мест, чем привязка перебирает целиком: захватываются только видимые глазу углы, рёбра и середины, а рядом с ними остаётся коробка, в которую тело было запечено."
    ],
    MoveStep = ["Move step", "Шаг смещения"],
    MoveStepHint = [
        "The step a moved piece lands on, in millimetres: 1 keeps every move on whole millimetres and 0 leaves the hand exact in fractions. It holds for both move tools, and holding Alt lifts it for one gesture.",
        "Шаг, на который ложится перемещаемая деталь, в миллиметрах: 1 держит любое перемещение на целых миллиметрах, 0 оставляет руку точной, долями. Действует на оба инструмента перемещения; удержание Alt снимает шаг на один жест."
    ],
    TurnStep = ["Turn step", "Шаг угла поворота"],
    TurnStepHint = [
        "The step a turn lands on, in degrees: 1 turns in whole degrees and 0 leaves the hand's own angle. The ring keeps the hand's travel between steps, and holding Alt lifts the step for one turn.",
        "Шаг, на который ложится поворот, в градусах: 1 поворачивает целыми градусами, 0 оставляет угол руки как есть. Кольцо копит ход руки между шагами; удержание Alt снимает шаг на один поворот."
    ],
    SnapTolerance = ["Tolerance", "Допуск"],
    SnapToleranceHint = [
        "How near a surface has to be to capture the drag, in millimetres; the piece lands flush on it, because the tolerance is where the snap fires.",
        "Насколько близко должна быть поверхность, чтобы захватить перетаскивание, в миллиметрах; деталь встаёт вплотную, потому что допуск — это расстояние срабатывания привязки."
    ],
    FloorStop = ["Floor stops every body", "Пол останавливает любое тело"],
    FloorStopHint = [
        "A dragged body stops at the invisible floor at Z = 0 whatever the two switches above say; a class that keeps its height is unchanged either way.",
        "Перетаскиваемое тело останавливается на невидимом полу Z = 0, что бы ни говорили два переключателя выше; изделие, которое держит высоту по классу, не меняется."
    ],
    ShowEveryTriangleEdge = ["Show every triangle edge", "Показывать все рёбра треугольников"],
    AllEdgesHint = [
        "Diagnostic: keeps the triangulation diagonals the form-edge view hides.",
        "Диагностика: оставляет диагонали триангуляции, которые скрывает вид форменных рёбер."
    ],
    ViewportDefaultsHint = [
        "These are the defaults of a new viewport; the open view keeps its own state.",
        "Это настройки нового вида; открытый вид сохраняет своё состояние."
    ],
    PanelOpacity = ["Panel opacity", "Непрозрачность панелей"],
    PanelOpacityHint = [
        "Lower values let the scene show through the chrome drawn over it.",
        "Меньшие значения позволяют сцене просвечивать сквозь панели над ней."
    ],
    ScenePanelVisible = ["Scene panel", "Панель сцены"],
    InspectorPanelVisible = ["Inspector panel", "Панель инспектора"],
    ResetPanels = ["Reset panels", "Сбросить панели"],
    PanelsHint = [
        "Panels float over the scene; the header buttons collapse or hide both at once.",
        "Панели плавают над сценой; кнопки в шапке сворачивают или скрывают обе сразу."
    ],
    ShortcutHidePanels = ["Hide all panels", "Скрыть все панели"],
    ShortcutCollapsePanels = ["Collapse all panels", "Свернуть все панели"],
    IconColor = ["Icon colour", "Цвет значков"],
    IconColorAuto = ["Automatic", "Автоматически"],
    IconColorAlways = ["Always", "Всегда"],
    IconColorNever = ["Never", "Никогда"],
    IconColorHint = [
        "Icons take their hue from the semantic family; Automatic falls back to monochrome below a 20 px raster.",
        "Значки берут оттенок из смыслового семейства; «Автоматически» переходит в монохромный при растре меньше 20 px."
    ],
    ResetAppearance = ["Reset", "Сбросить"],
    ResetAppearanceHint = [
        "Restores the default palette, accent, opacity and icon colour.",
        "Возвращает палитру, акцент, прозрачность и цвет значков по умолчанию."
    ],
    ShortcutsHint = [
        "The same keys the ribbon, the header and the settings page name.",
        "Те же клавиши, что названы на ленте, в заголовке и в строке состояния."
    ],
    ShortcutNewScene = ["Open an empty scene in a new tab", "Открыть пустую сцену в новой вкладке"],
    ShortcutCloseTab = ["Close the active tab", "Закрыть активную вкладку"],
    ShortcutSave = ["Save the scene", "Сохранить сцену"],
    ShortcutUndo = ["Undo", "Отменить"],
    ShortcutRedo = ["Redo", "Повторить"],
    ShortcutPalette = ["Command palette", "Палитра команд"],
    ShortcutAssistant = ["Assistant", "Ассистент"],

    // ── The assistant's panel, its two modes and what a turn reports ───
    AssistantYou = ["You", "Вы"],
    AssistantAgent = ["Agent", "Агент"],
    AssistantTool = ["Tool", "Инструмент"],
    AssistantNote = ["Note", "Заметка"],
    AssistantError = ["Error", "Ошибка"],
    AssistantCopy = ["Copy", "Копировать"],
    AssistantWorking = ["The agent is working… {} s · request {}", "Агент работает… {} с · запрос {}"],
    AssistantWorkingStep = ["now: {}", "сейчас: {}"],
    AssistantUiAction = ["Assistant: {}", "Ассистент: {}"],
    AssistantPlaceholder = ["Ask for a change, or ask what is in the scene", "Попросите изменить изделие или спросите, что в сцене"],
    AssistantSend = ["Send", "Отправить"],
    AssistantAttach = ["Attach image", "Прикрепить изображение"],
    AssistantAttachHint = [
        "Attach PNG, JPEG or WebP images to this message",
        "Прикрепить изображения PNG, JPEG или WebP к сообщению"
    ],
    AssistantAttachmentFiles = ["PNG, JPEG and WebP images", "Изображения PNG, JPEG и WebP"],
    AssistantAttachmentRemove = ["Remove image", "Убрать изображение"],
    AssistantClear = ["New chat", "Новый чат"],
    AssistantClearHint = ["Clear the conversation and start a new chat session", "Очистить переписку и начать новый сеанс чата"],
    AssistantClearBusy = ["Stop the turn before clearing the chat", "Остановите ответ перед очисткой чата"],
    AssistantInfo = ["Session info", "Сведения о сеансе"],
    AssistantInfoHint = ["Model, messages, calls and token usage", "Модель, сообщения, вызовы и расход токенов"],
    AssistantInfoTitle = ["Session", "Сеанс"],
    AssistantInfoProcess = ["Process: {}", "Процесс: {}"],
    AssistantInfoEndpoint = ["Endpoint: {} · model: {}", "Адрес: {} · модель: {}"],
    AssistantInfoNone = ["No model connected", "Модель не подключена"],
    AssistantInfoCounts = [
        "Messages: {} · turns: {} · last calls: {} · last time: {} s",
        "Сообщений: {} · ответов: {} · вызовов: {} · время: {} с"
    ],
    AssistantInfoUsage = [
        "Session tokens: {} prompt, {} completion, {} total, {} cached",
        "Токены сеанса: {} вход, {} выход, {} всего, {} кэш"
    ],
    AssistantInfoLastUsage = [
        "Last turn: {} prompt, {} completion, {} total, {} cached",
        "Последний ответ: {} вход, {} выход, {} всего, {} кэш"
    ],
    AssistantInfoNoUsage = ["Usage: not reported by this backend", "Расход токенов: этот backend его не сообщает"],
    AssistantInfoSession = ["Session id: {}", "Идентификатор сеанса: {}"],
    AssistantReasoning = ["Thinking", "Размышления"],
    AssistantReasoningHint = ["Show or hide the model's reasoning", "Показать или скрыть рассуждения модели"],
    AssistantReasoningNone = ["Reasoning: not reported by this backend", "Рассуждения: этот backend их не сообщает"],
    AssistantStatusReady = ["Ready", "Готово"],
    AssistantStatusThinking = ["Thinking…", "Думает…"],
    AssistantStatusWaiting = ["Waiting for model…", "Ждёт ответа модели…"],
    AssistantStatusExecuting = ["Executing {}…", "Выполняет {}…"],
    AssistantStatusStopped = ["Stopped", "Остановлено"],
    AssistantStatusError = ["Stopped: backend error", "Остановлено: ошибка backend"],
    AssistantStatusIdleTimeout = ["Stopped: idle timeout", "Остановлено: тайм-аут ожидания"],
    AssistantSendBusy = ["Stop the turn before sending", "Остановите ход перед отправкой"],
    AssistantStatusLimit = ["Paused: reply limit {}", "Пауза: достигнут лимит ответов {}"],
    AssistantStatusOutputLimit = ["Paused: output-token limit", "Пауза: лимит выходных токенов"],
    AssistantStatusReplies = ["{} replies", "Ответов: {}"],
    AssistantStatusTokens = ["turn {} · session {}", "ход {} · сеанс {}"],
    AssistantStatusCost = ["cost {}", "стоимость {}"],
    AssistantStatusWarning = ["Warning: turn {} reached {}", "Предупреждение: {} хода достиг {}"],
    AssistantStatusNoStep = ["No step yet", "Шага пока нет"],
    AssistantStatusChecklist = ["checklist {}", "план работы {}"],
    AssistantMetricTokens = ["tokens", "токены"],
    AssistantMetricCost = ["cost", "стоимость"],
    AssistantDetails = ["Turn details", "Подробности хода"],
    AssistantDetailsExpand = ["Details", "Подробнее"],
    AssistantDetailsCollapse = ["Hide details", "Скрыть подробности"],
    AssistantDetailsCostNone = ["Cost: not reported by this backend", "Стоимость: этот backend её не сообщает"],
    AssistantDetailsTurnUsage = [
        "Turn tokens: {} prompt, {} completion, {} total, {} cached",
        "Токены хода: {} вход, {} выход, {} всего, {} кэш"
    ],
    AssistantDetailsSessionUsage = [
        "Session tokens: {} prompt, {} completion, {} total, {} cached",
        "Токены сеанса: {} вход, {} выход, {} всего, {} кэш"
    ],
    AssistantDetailsTurnCost = ["Turn cost: {}", "Стоимость хода: {}"],
    AssistantDetailsSessionCost = ["Session cost: {}", "Стоимость сеанса: {}"],
    AssistantLimitNotice = [
        "Turn paused at the {}-reply limit. History is kept.",
        "Ход приостановлен на лимите ответов {}. История сохранена."
    ],
    AssistantOutputLimitNotice = [
        "The model's replies kept hitting the output-token limit, so the turn paused. Continue asks it to carry on from where it stopped.",
        "Ответы модели несколько раз упирались в лимит выходных токенов, поэтому ход приостановлен. «Продолжить» попросит её продолжить с места остановки."
    ],
    AssistantContinue = ["Continue", "Продолжить"],
    AssistantContinueHint = [
        "Continue the turn with a fresh reply allowance",
        "Продолжить ход с новым запасом ответов"
    ],
    AssistantChats = ["Chats", "Чаты"],
    AssistantChatsCount = ["Chats ({})", "Чаты ({})"],
    AssistantChatsHint = [
        "Saved chats — search, open, rename, pin or delete",
        "Сохранённые чаты — поиск, открыть, переименовать, закрепить или удалить"
    ],
    AssistantChatSearch = ["Search chats…", "Поиск чатов…"],
    AssistantChatSearchHint = [
        "Search titles, projects, models and transcript text",
        "Поиск по названию, проекту, модели и тексту переписки"
    ],
    AssistantChatNoMatch = ["No chats match", "Нет подходящих чатов"],
    AssistantChatEmpty = [
        "No saved chats yet. Chats are saved automatically.",
        "Сохранённых чатов пока нет. Чаты сохраняются автоматически."
    ],
    AssistantChatCurrent = ["Current", "Текущий"],
    AssistantChatOpen = ["Open", "Открыть"],
    AssistantChatRename = ["Rename", "Переименовать"],
    AssistantChatRenameHint = [
        "Enter saves, Escape cancels; leave blank to follow the project or chat title",
        "Enter сохраняет, Escape отменяет; пустое имя следует за проектом или названием чата"
    ],
    AssistantChatRenameField = ["Chat name", "Название чата"],
    AssistantChatDelete = ["Delete", "Удалить"],
    AssistantChatDeleteTitle = ["Delete “{}”?", "Удалить «{}»?"],
    AssistantChatDeleteBody = [
        "This saved chat and its transcript are removed permanently. The document is not changed.",
        "Сохранённый чат и его переписка удаляются безвозвратно. Документ не меняется."
    ],
    AssistantChatDeleteConfirm = ["Delete chat", "Удалить чат"],
    AssistantChatDeleteBusy = ["Stop the turn before deleting the current chat", "Остановите ответ перед удалением текущего чата"],
    AssistantChatDeleteDone = ["Chat deleted", "Чат удалён"],
    AssistantChatPin = ["Pin", "Закрепить"],
    AssistantChatUnpin = ["Unpin", "Открепить"],
    AssistantChatPinHint = ["Pinned chats are never pruned", "Закреплённые чаты никогда не удаляются автоматически"],
    AssistantChatLocked = [
        "This chat is open in another window; it is read-only here",
        "Этот чат открыт в другом окне; здесь он только для чтения"
    ],
    AssistantChatBusyOpen = ["Stop the turn before switching chats", "Остановите ответ перед сменой чата"],
    AssistantChatRestored = ["Restored the last chat", "Восстановлен последний чат"],
    AssistantChatRecovered = [
        "The transcript was recovered up to its last complete record",
        "Переписка восстановлена до последней целой записи"
    ],
    AssistantChatProjectMismatch = [
        "Saved with “{}”; the open project is “{}”",
        "Сохранён с «{}»; открытый проект — «{}»"
    ],
    AssistantChatSaveError = ["Could not save the chat: {}", "Не удалось сохранить чат: {}"],
    AssistantSavedChatsHeading = ["Saved chats", "Сохранённые чаты"],
    AssistantSessionsRetention = ["Keep chats for", "Хранить чаты"],
    AssistantSessionsRetentionOff = ["Keep forever", "Хранить всегда"],
    AssistantSessionsRetentionHint = [
        "Older chats are removed automatically; pinned chats are never pruned.",
        "Старые чаты удаляются автоматически; закреплённые не удаляются."
    ],
    AssistantSessionsMaxCount = ["Limit saved chats to", "Ограничить число чатов"],
    AssistantSessionsMaxSize = ["Limit stored size to", "Ограничить размер хранилища"],
    AssistantSessionsDaysUnit = ["days", "дн."],
    AssistantSessionsChatsUnit = ["chats", "чатов"],
    AssistantSessionsMaUnit = ["MB", "МБ"],
    AssistantSessionsPrune = ["Prune now", "Очистить сейчас"],
    AssistantSessionsPruneConfirm = ["Prune eligible chats?", "Удалить подходящие чаты?"],
    AssistantSessionsPruneBody = [
        "Chats over the retention policy will be deleted. Pinned chats are never removed.",
        "Чаты старше срока или сверх лимита будут удалены. Закреплённые чаты не удаляются."
    ],
    AssistantSessionsPruneAccept = ["Prune", "Очистить"],
    AssistantSessionsPruneDone = [
        "Removed {} chats ({} remaining, {} pinned)",
        "Удалено чатов: {} (осталось {}, закреплено {})"
    ],
    AssistantSessionsPruneCancel = ["Cancel", "Отмена"],
    AssistantSessionsStorePath = ["Stored in {}", "Хранилище: {}"],
    AssistantSessionsPinnedExceeds = [
        "Pinned chats exceed the configured limit; unpin some or raise the limit.",
        "Закреплённые чаты превышают лимит; открепите часть или увеличьте лимит."
    ],
    AssistantLimitsHeading = ["Limits and control", "Лимиты и управление"],
    AssistantLimitReplies = ["Limit replies per turn", "Ограничивать число ответов за ход"],
    AssistantLimitRepliesHint = [
        "Off: a turn runs until Stop. On: the turn pauses at the set number of model replies.",
        "Выкл.: ход идёт до «Остановить». Вкл.: ход приостанавливается после заданного числа ответов модели."
    ],
    AssistantLimitRepliesField = ["Replies per turn", "Ответов за ход"],
    AssistantLimitRepliesOff = ["Unlimited until Stop", "Без лимита до «Остановить»"],
    AssistantLimitTokens = ["Warn at turn token threshold", "Предупреждать при пороге токенов за ход"],
    AssistantLimitTokenField = ["Turn token threshold", "Порог токенов за ход"],
    AssistantLimitCost = ["Warn at turn cost threshold", "Предупреждать при пороге стоимости за ход"],
    AssistantLimitCostField = ["Turn cost threshold", "Порог стоимости за ход"],
    AssistantLimitSoftHint = ["Warning only: the turn continues.", "Только предупреждение: ход продолжается."],
    AssistantLimitCostHint = [
        "Shown only when the backend reports cost.",
        "Показывается, только если backend сообщает стоимость."
    ],
    AssistantIdleTimeout = ["Idle timeout", "Тайм-аут ожидания"],
    AssistantIdleTimeoutHint = [
        "Stop reading after this many seconds without bytes; this does not limit the whole answer.",
        "Прекратить чтение после стольких секунд без байтов; это не ограничивает весь ответ."
    ],
    AssistantLimitsSafety = [
        "Default: 12 replies per turn and a warning at 100 000 turn tokens. Consent and dangerous-action confirmations are still asked, and Stop always works.",
        "По умолчанию: 12 ответов за ход и предупреждение на 100 000 токенов хода. Согласие на отправку и подтверждение опасных действий спрашиваются всегда, «Остановить» работает всегда."
    ],
    AssistantInputHint = [
        "Enter sends · Shift+Enter adds a line",
        "Enter отправляет · Shift+Enter переносит строку"
    ],
    AssistantInputResize = [
        "Resize message field — drag the top edge",
        "Изменить высоту поля сообщения — потяните верхний край"
    ],
    AssistantRetry = ["Retry", "Повторить"],
    AssistantRetryHint = ["Send the last message again", "Отправить последнее сообщение ещё раз"],
    AssistantRetryBusy = ["Stop the turn before retrying", "Остановите ответ перед повтором"],
    AssistantRetryNone = ["No message to retry yet", "Пока нечего повторять"],
    AssistantCopyMessage = ["Copy message", "Копировать сообщение"],
    AssistantJumpLatest = ["↓ Latest", "↓ К последнему"],
    AssistantJumpLatestHint = ["Scroll to the newest message", "Прокрутить к последнему сообщению"],
    AssistantQuickProcess = ["Process: {}", "Процесс: {}"],
    AssistantQuickEndpoint = ["{} · {}", "{} · {}"],
    AssistantQuickNone = ["No model", "Нет модели"],
    AssistantQuickHint = ["Open the assistant settings", "Открыть настройки ассистента"],
    AssistantAttachmentLimit = [
        "A message may carry at most {} images",
        "К сообщению можно прикрепить не больше {} изображений"
    ],
    RefusalAssistantAttachUnsupported = [
        "This backend does not accept images; remove them or switch to a vision model",
        "Этот backend не принимает изображения; уберите их или выберите модель со зрением"
    ],
    AssistantStop = ["Stop", "Остановить"],
    AssistantPlanMode = ["Plan", "План"],
    AssistantBuildMode = ["Build", "Сборка"],
    AssistantPlanHint = [
        "Plan: the agent answers with the commands it would run, and nothing is written.",
        "План: агент отвечает командами, которые выполнил бы, и ничего не записывает."
    ],
    AssistantBuildHint = [
        "Build: the next answer may change the document. Every answer is one undo entry.",
        "Сборка: следующий ответ может изменить документ. Каждый ответ — одна запись в истории."
    ],
    AssistantWays = [
        "Two ways to give the assistant a model: an address it answers at, or an agent process already installed on this machine. One is enough.",
        "Два способа дать ассистенту модель: адрес, по которому она отвечает, или процесс агента, уже установленный на этой машине. Достаточно одного."
    ],
    AssistantByAddress = ["Connect by address", "Подключить по адресу"],
    AssistantByProcess = ["Run an agent process (advanced)", "Запустить процесс агента (для опытных)"],
    AssistantEndpoint = ["Endpoint", "Адрес"],
    AssistantEndpointHint = [
        "The OpenAI-compatible base URL a model is asked at, for example https://api.example.com/v1. A server on this machine is the same field with its own address.",
        "Базовый адрес модели в формате OpenAI, например https://api.example.com/v1. Сервер на этой машине — то же поле со своим адресом."
    ],
    AssistantEndpointProblem = ["The address cannot be used: {}", "Адрес нельзя использовать: {}"],
    AssistantProblemFix = [
        "{} Fix it in Settings › Assistant.",
        "{} Исправьте это в «Настройки → Ассистент»."
    ],
    AssistantEndpointNeedsScheme = [
        "it must start with http:// or https://",
        "он должен начинаться с http:// или https://"
    ],
    AssistantEndpointDoubled = [
        "it contains a second http:// or https:// — a URL was pasted into a URL",
        "в нём второй раз встречается http:// или https:// — адрес вставлен в уже введённый адрес"
    ],
    AssistantEndpointNoHost = ["the address has no name after the scheme", "в адресе нет имени после схемы"],
    AssistantEndpointSpace = [
        "it contains a space or a line break",
        "в нём есть пробел или перевод строки"
    ],
    AssistantEndpointHasCompletion = [
        "it ends with /chat/completions, which the program adds itself",
        "он оканчивается на /chat/completions — программа добавляет его сама"
    ],
    AssistantWhatNext = [
        "Send a message in the assistant panel. The first message to a new address asks once before anything leaves this machine.",
        "Отправьте сообщение в панели ассистента. Перед первым сообщением на новый адрес программа один раз спросит и покажет, что уходит с этой машины."
    ],
    AssistantModel = ["Model", "Модель"],
    AssistantModelHint = [
        "The model name the endpoint answers with, spelled the way the endpoint spells it.",
        "Имя модели, которым отвечает адрес, ровно так, как его пишет сам адрес."
    ],
    AssistantProvider = ["Provider", "Провайдер"],
    AssistantProviderHint = [
        "A known address fills the field below; the field stays yours to type in, and *Other address* keeps whatever is already there.",
        "Известный адрес заполнит поле ниже; поле остаётся вашим, и «Другой адрес» оставляет в нём то, что уже введено."
    ],
    AssistantProviderOpenCodeGo = ["OpenCode Go", "OpenCode Go"],
    AssistantProviderOpenCode = ["OpenCode", "OpenCode"],
    AssistantProviderDeepSeek = ["DeepSeek", "DeepSeek"],
    AssistantProviderOpenAi = ["OpenAI", "OpenAI"],
    AssistantProviderOllama = ["Ollama (this computer)", "Ollama (этот компьютер)"],
    AssistantProviderLmStudio = ["LM Studio (this computer)", "LM Studio (этот компьютер)"],
    AssistantProviderCustom = ["Other address", "Другой адрес"],
    AssistantModelsList = ["List models", "Показать модели"],
    AssistantModelsListHint = [
        "Asks the endpoint which models it answers and puts them beside the field. Nothing is sent but the request.",
        "Спросит у адреса, какими моделями он отвечает, и покажет их рядом с полем. Ничего, кроме запроса, не отправляется."
    ],
    AssistantModelsListing = ["Asking the endpoint for its models…", "Запрашиваю у адреса список моделей…"],
    AssistantModelsNone = ["The endpoint lists no models.", "Адрес не сообщил ни одной модели."],
    AssistantModelsFailed = ["The models could not be listed: {}", "Не удалось получить список моделей: {}"],
    AssistantModelsPick = ["Choose a model the endpoint listed", "Выберите модель из списка адреса"],
    AssistantModelNamed = ["{} ({})", "{} ({})"],
    AssistantProcessWins = [
        "An agent process named here runs the loop itself; the model address above is used while that command is empty.",
        "Процесс агента, названный здесь, ведёт работу сам; адрес модели выше используется, пока эта команда пуста."
    ],
    AssistantKeyHint = [
        "The key comes from Z3L_AGENT_KEY, else from agent-key with mode 0600 beside this settings file, and is never written here.",
        "Ключ берётся из Z3L_AGENT_KEY, иначе из файла agent-key с правами 0600 рядом с этим файлом настроек, и никогда не пишется здесь."
    ],
    AssistantConsentList = ["Endpoints this workspace sends to", "Адреса, куда мастерская отправляет"],
    AssistantConsentNone = [
        "No endpoint has been agreed to yet: the first message to one asks first.",
        "Пока ни один адрес не подтверждён: перед первым сообщением программа спросит."
    ],
    AssistantConsentForget = ["Forget", "Забыть"],
    AssistantConsentUse = ["Use again", "Использовать снова"],
    AssistantConsentTitle = ["Send to this endpoint?", "Отправлять на этот адрес?"],
    AssistantConsentBody = [
        "Your messages and the program's own description of what it can do leave this machine for {}. Nothing else is sent.",
        "Ваши сообщения и описание того, что умеет программа, уходят с этой машины на {}. Больше ничего не отправляется."
    ],
    AssistantConsentDeny = ["Not now", "Не сейчас"],
    AssistantNotConfigured = [
        "No model is connected yet, so there is nobody to answer. The editor works without one.",
        "Модель ещё не подключена, отвечать некому. Редактор работает и без неё."
    ],
    AssistantChecklist = ["Checklist", "План работы"],
    AssistantFindings = ["Findings", "Замечания"],
    AssistantFindingsNone = ["No rule has a finding.", "Правила замечаний не нашли."],
    AssistantFindingsMore = ["and {} more", "и ещё {}"],
    AssistantFindingsBadge = ["Findings {} · {}", "Замечания {} · {}"],
    AssistantFindingsBadgeEmpty = ["Findings 0", "Замечания 0"],
    AssistantFindingsErrorShort = ["{}E", "{}О"],
    AssistantFindingsWarningShort = ["{}W", "{}П"],
    AssistantFindingsInfoShort = ["{}I", "{}С"],
    AssistantFindingsHint = [
        "Findings: {} errors, {} warnings, {} info. Click to show or hide the list.",
        "Замечания: ошибок {}, предупреждений {}, сведений {}. Нажмите, чтобы показать или скрыть список."
    ],
    AssistantFindingsTitle = ["Findings ({})", "Замечания ({})"],
    AssistantFindingsRuleAll = ["All rules", "Все правила"],
    AssistantFindingsNodes = ["nodes {}", "узлы {}"],
    AssistantFindingsConnections = ["{} connections", "Соединений: {}"],
    AssistantFindingsRepeated = ["{} findings", "Замечаний: {}"],
    AssistantFindingsNoMatch = ["No finding matches the filter.", "Нет замечаний под этот фильтр."],
    AssistantFindingsCommands = ["Commands: {}", "Команды: {}"],
    AssistantFindingsSuggestFix = ["Suggest fix", "Предложить исправление"],
    AssistantFindingsFixPlan = [
        "Plan: {} command(s); nothing will be written.",
        "План: команд — {}, ничего не будет записано."
    ],
    AssistantFindingsFixBuild = [
        "Build: {} command(s) will apply as one undo entry.",
        "Сборка: команд — {} будет применено одной записью истории."
    ],
    AssistantFindingsFixConfirmPlan = ["Run plan", "Показать план"],
    AssistantFindingsFixConfirmBuild = ["Apply fix", "Применить исправление"],
    FindingSeverityError = ["Error", "Ошибка"],
    FindingSeverityWarning = ["Warning", "Предупреждение"],
    FindingSeverityInfo = ["Info", "Сведения"],
    FindingsCheckScene = ["Check scene", "Проверить сцену"],
    FindingsCheckHint = [
        "Run the scene rules and show their findings.",
        "Запустить правила сцены и показать замечания."
    ],
    FindingsSceneOk = ["Scene check: no findings.", "Проверка сцены: замечаний нет."],
    FindingsSceneCount = ["Scene check: {}", "Проверка сцены: {}"],
    StatusWarnings = ["{} warning(s)", "Предупреждений: {}"],
    StatusFindings = ["{} finding(s): {}", "Замечаний: {} — {}"],
    StatusWarningFirst = ["{} warning: {}", "Предупреждение: {}"],
    FindingsLocation = [
        "at ({}, {}, {}) mm, depth {} mm",
        "в ({}, {}, {}) мм, глубина {} мм"
    ],
    FindingApproximateSuffix = [" (approximate)", " (приблизительно)"],
    CommandWarningLine = ["{}: {} — {}", "{}: {} — {}"],
    AssistantPlanLine = [
        "Plan: {} would be created, {} changed, {} removed. Nothing is written.",
        "План: создать {}, изменить {}, удалить {}. Ничего не записано."
    ],
    AssistantLandedLine = [
        "{} created, {} changed, {} removed, as one undo entry.",
        "Создано {}, изменено {}, удалено {}, одной записью истории."
    ],
    AssistantRolledBackLine = [
        "Refused: a step failed and the answer took back its {} created, {} changed, {} removed.",
        "Отказ: шаг не выполнился, и ответ отменил созданные {}, изменённые {}, удалённые {}."
    ],
    AssistantRefusedPart = ["The step's own words: {}", "Слова самого шага: {}"],
    AssistantStoppedLine = [
        "The turn was stopped. The document is what the last answer left.",
        "Ход остановлен. Документ в том виде, каким его оставил последний ответ."
    ],
    AssistantRepeatedLine = [
        "The same steps already ran in this turn; nothing was dispatched a second time.",
        "Эти же шаги уже выполнились в этом ходе; второй раз ничего не отправлено."
    ],
    AssistantReplyTruncatedLine = [
        "The model reply stopped at its output-token limit (finish_reason=length); it is cut off, not complete. Continue from where it stopped and do not claim the work is done.",
        "Ответ модели оборван на лимите выходных токенов (finish_reason=length); он неполный. Продолжите с места остановки и не объявляйте работу завершённой."
    ],
    AssistantBatchLimitLine = [
        "Stopped: this turn reached its {}-batch limit. Report what is done so far and ask the person before continuing.",
        "Остановлено: ход достиг лимита в {} пакетов. Сообщите, что сделано, и спросите человека, прежде чем продолжить."
    ],
    AssistantToolLimitLine = [
        "Stopped: this turn reached its {}-tool-call limit. Report what is done so far and ask the person before continuing.",
        "Остановлено: ход достиг лимита в {} вызовов инструментов. Сообщите, что сделано, и спросите человека, прежде чем продолжить."
    ],
    AssistantRepeatedReadLine = [
        "This identical read already ran in this turn; its answer is in the history. Use it and proceed instead of asking again.",
        "Этот же запрос на чтение уже выполнялся в этом ходе; его ответ есть в истории. Используйте его и продолжайте."
    ],
    AssistantIdleLoopLine = [
        "Stopped: this turn made no document change for {} rounds. Report the decision state and ask the person before continuing.",
        "Остановлено: ход не менял документ {} раундов. Сообщите состояние решения и спросите человека, прежде чем продолжить."
    ],
    AssistantVerifyRequiredLine = [
        "Not accepted: a build batch in this turn has no passing `blueprint_verify` on the current scene. Call `blueprint_verify` with the Blueprint and wait for `verdict: PASS` before declaring the build done.",
        "Не принято: после построения в этом ходе нет успешного `blueprint_verify` для текущей сцены. Вызовите `blueprint_verify` с Blueprint и дождитесь `verdict: PASS`, прежде чем объявлять постройку завершённой."
    ],
    ShortcutProjection = ["Perspective / orthographic", "Перспектива / ортогональ"],
    ShortcutGrid = ["Toggle the drawing grid", "Переключить сетку рисования"],
    ShortcutCancel = ["Cancel the current tool", "Отменить текущий инструмент"],
    ShortcutOrbit = ["Orbit", "Облёт"],
    ShortcutPan = ["Pan", "Панорама"],
    ShortcutZoom = ["Zoom", "Масштаб"],

    // ── Commands (engine) ────────────────────────────────────────
    CmdCreateDrilling = ["Create drilling", "Создать сверловку"],
    CmdReplaceDrilling = ["Change drilling", "Изменить сверловку"],
    CmdApplyBlank = ["Apply blank", "Применить заготовку"],
    DrillingLineLength = ["Line length", "Длина линии"],
    DrillingPitch = ["Pitch", "Шаг"],
    FastenerNone = ["The directory carries no fastener records.", "В каталоге нет записей крепежа."],
    FastenerLineGone = [
        "The fastener line is no longer on the panel.",
        "Линии крепежа больше нет на панели."
    ],
    FastenerNotCreated = [
        "The fastener line could not be created.",
        "Не удалось создать линию крепежа."
    ],
    CmdApplyDrilling = ["Apply drilling", "Сверлить"],
    CmdRemoveDrilling = ["Remove drilling", "Удалить сверловку"],
    // ── Fastener joints (K13) ───────────────────────────────────────────────
    CmdCreateConnection = ["Create joint", "Создать соединение"],
    CmdJoinConnection = ["Join the fastener to a board", "Соединить крепёж с панелью"],
    CmdSetConnectionFastener = ["Set joint fastener", "Задать крепёж соединения"],
    CmdSetConnectionJoints = ["Set joint panels", "Задать панели соединения"],
    CmdSetConnectionSpan = ["Set joint run", "Задать участок соединения"],
    CmdSetConnectionRule = ["Set joint rule", "Задать правило соединения"],
    CmdSetConnectionPlug = ["Set joint plug", "Задать заглушку соединения"],
    CmdSetConnectionPatch = ["Measure the contact patch", "Учитывать пятно контакта"],
    JointWith = ["Joint: {} · {}", "Соединение: {} · {}"],
    JointAlone = ["this board only", "только эта панель"],
    JointAcross = ["this board and {}", "эта панель и {}"],
    JointPieceOne = ["{} piece", "{} шт."],
    JointPieceFew = ["{} pieces", "{} шт."],
    JointPieceMany = ["{} pieces", "{} шт."],
    JointNoRun = ["no run: the patch meets nothing", "крепежа нет: пятно контакта пустое"],
    JointPatchField = ["Contact patch", "Пятно контакта"],
    JointRuleField = ["Rule", "Правило"],
    JointRuleRecord = ["As the record's", "Как у записи"],
    JointSecondField = ["Against", "К панели"],
    JointStretch = ["run {} mm", "участок {} мм"],
    JointSecondNone = ["no second board", "без второй панели"],
    JointSecondSearch = ["Search boards", "Поиск панелей"],
    JointSecondNoMatch = ["No board matches.", "Подходящих панелей нет."],
    JointRemove = ["Remove the joint", "Удалить соединение"],
    JointFastenerMissing = ["Record {} is not in the directory", "Записи {} нет в каталоге"],
    CmdRemoveConnection = ["Remove joint", "Удалить соединение"],
    // ── Drafting: dimensions and annotations (Z1, ADR 0427; Z2 tools) ───────
    ToolDimensionHorizontal = ["Horizontal dimension", "Горизонтальный размер"],
    ToolDimensionVertical = ["Vertical dimension", "Вертикальный размер"],
    ToolDimensionAligned = ["Aligned dimension", "Выровненный размер"],
    ToolDimensionBaseline = ["From base", "От базы"],
    ToolDimensionChain = ["Chain", "Цепочка"],
    ToolDimensionArcLength = ["Arc length", "Длина дуги"],
    ToolDimensionOrdinate = ["Ordinate", "Ордината"],
    DimensionStepPoint = [
        "Dimension · click the point  ·  Esc cancels",
        "Размер · щёлкните точку  ·  Esc отмена"
    ],
    DimensionStepAngularVertex = [
        "Angular dimension · click the vertex  ·  Esc cancels",
        "Угловой размер · щёлкните вершину угла  ·  Esc отмена"
    ],
    DimensionStepAngularRay = [
        "Angular dimension · click a point on the first ray  ·  Esc cancels",
        "Угловой размер · щёлкните точку на первой стороне  ·  Esc отмена"
    ],
    DimensionStepAngularEnd = [
        "Angular dimension · click a point on the second ray  ·  Esc cancels",
        "Угловой размер · щёлкните точку на второй стороне  ·  Esc отмена"
    ],
    DimensionStepCurve = [
        "Dimension · click a circle or arc  ·  Esc cancels",
        "Размер · щёлкните окружность или дугу  ·  Esc отмена"
    ],
    DimensionStepNextPoint = [
        "Dimension · click the next point, Enter finishes  ·  Esc cancels",
        "Размер · щёлкните следующую точку, Enter завершает  ·  Esc отмена"
    ],
    DimensionStepPlace = [
        "Dimension · move to place it, click or Enter commits  ·  Esc cancels",
        "Размер · двигайте для размещения, клик или Enter ставит  ·  Esc отмена"
    ],
    DimensionCard = ["Dimension", "Размер"],
    DimensionPlacement = ["Placement", "Размещение"],
    DimensionStyle = ["Style", "Оформление"],
    DimensionLineOffset = ["Line offset", "Отступ линии"],
    DimensionTextOffset = ["Text position", "Положение текста"],
    DimensionLeaderAngle = ["Leader angle", "Угол выноски"],
    DimensionTextHeight = ["Text height", "Высота текста"],
    DimensionPrecision = ["Decimals", "Знаков после запятой"],
    DimensionUnit = ["Units", "Единицы"],
    DimensionUnitMillimetres = ["Millimetres", "Миллиметры"],
    DimensionUnitCentimetres = ["Centimetres", "Сантиметры"],
    DimensionReference = ["Reference size", "Справочный размер"],
    DimensionTerminators = ["Terminators", "Ограничители"],
    DimensionArrows = ["Arrows", "Стрелки"],
    DimensionTicks = ["Ticks", "Засечки"],
    DimensionOrientation = ["Direction", "Направление"],
    DimensionSmart = ["Smart", "Авто"],
    DimensionHorizontal = ["Horizontal", "Горизонтально"],
    DimensionVertical = ["Vertical", "Вертикально"],
    DimensionAligned = ["Aligned", "Повернуть"],
    DimensionOverride = ["Override value", "Переопределить значение"],
    DimensionMeasured = ["Measured", "Измерено"],
    DimensionValue = ["Value", "Значение"],
    DimensionRemove = ["Remove dimension", "Удалить размер"],
    DimensionStale = ["The measured geometry is gone: {}", "Измеряемая геометрия пропала: {}"],
    CmdCreateDimension = ["Create dimension", "Создать размер"],
    CmdSetDimension = ["Edit dimension", "Изменить размер"],
    CmdRemoveDimension = ["Remove dimension", "Удалить размер"],
    CmdConvertDimension = ["Convert dimension", "Преобразовать размер"],
    CmdCreateAnnotation = ["Create annotation", "Создать надпись"],
    CmdSetAnnotation = ["Edit annotation", "Изменить надпись"],
    CmdRemoveAnnotation = ["Remove annotation", "Удалить надпись"],
    CmdConvertAnnotation = ["Convert annotation", "Преобразовать надпись"],
    CmdSetInstanceDrill = ["Switch the model's drilling", "Переключить сверловку модели"],
    // The instance card: the model's lines and the switch that gates them (O39).
    SectionModelLines = ["Model lines", "Линии модели"],
    InstanceLineThrough = ["«{}»: Ø{} mm, through", "«{}»: Ø{} мм, сквозное"],
    InstanceLineBlind = ["«{}»: Ø{} mm, {} mm deep", "«{}»: Ø{} мм, глубина {} мм"],
    InstanceNoLine = ["The model carries no line of drilling.", "В модели нет линий сверловки."],
    InstanceDrillOn = ["Drill with the model's line", "Сверлить по линии модели"],
    InstanceDrillOff = [
        "The model's line is switched off: the fastener is placed and nothing is drilled.",
        "Линия модели отключена: крепёж ставится, но сверловки нет."
    ],
    InstanceModelMissingRecord = [
        "The model of «{}» is not available: the catalogue record is missing, so no model is drawn.",
        "Модель «{}» недоступна: запись каталога не найдена, поэтому модель не показана."
    ],
    InstanceModelNoPart = [
        "The model of «{}» is not available: the record has no model file, so no model is drawn.",
        "Модель «{}» недоступна: у записи нет файла модели, поэтому модель не показана."
    ],
    InstanceModelMissingPart = [
        "The model of «{}» is not available: the model file {} is missing, so no model is drawn.",
        "Модель «{}» недоступна: файл модели {} не найден, поэтому модель не показана."
    ],
    InstanceModelChanged = [
        "The model of «{}» is not available: the model file changed after the record was linked, so no model is drawn.",
        "Модель «{}» недоступна: файл модели изменился после привязки записи, поэтому модель не показана."
    ],
    InstanceModelRefused = [
        "The model of «{}» is not available: {}, so no model is drawn.",
        "Модель «{}» недоступна: {}, поэтому модель не показана."
    ],
    InstanceModelCycle = [
        "The model of «{}» is not available: the part documents reference one another in a cycle, so no model is drawn.",
        "Модель «{}» недоступна: документы модели ссылаются друг на друга по кругу, поэтому модель не показана."
    ],
    InstanceModelTooDeep = [
        "The model of «{}» is not available: the nesting is deeper than this build allows, so no model is drawn.",
        "Модель «{}» недоступна: вложенность глубже допустимой, поэтому модель не показана."
    ],
    InstanceModelBudget = [
        "The model of «{}» is not available: too many part documents were read, so no model is drawn.",
        "Модель «{}» недоступна: прочитано слишком много документов модели, поэтому модель не показана."
    ],
    FastenerNoModel = [
        "{} has no model file, so no fastener body is drawn.",
        "У записи {} нет файла модели, поэтому тело крепежа не показано."
    ],
    FastenerModelUnavailable = [
        "The model file {} of {} is not available, so no fastener body is drawn.",
        "Файл модели {} для {} недоступен, поэтому тело крепежа не показано."
    ],
    // The factory's preset on the drilling card (O38): the list, the row's name and the sentence
    // a segment earns when the standards lost the blank it was made by.
    DrillingBlank = ["Blank", "Заготовка"],
    DrillingNoBlank = ["Not from a blank", "Не из заготовки"],
    DrillingBlankLost = [
        "The standards no longer hold «{}»; the segment still drills the numbers it stored.",
        "В стандартах больше нет «{}»; сверловка по-прежнему сверлит сохранённые числа."
    ],
    CmdCreateCamera = ["Create camera", "Создать камеру"],
    CmdCreateLight = ["Create light", "Создать источник света"],
    CmdSetCameraAim = ["Aim camera", "Навести камеру"],
    CmdSetLightAim = ["Aim light", "Навести свет"],
    CmdCreateLightRig = ["Stage a light rig", "Расставить набор света"],
    SectionAim = ["Aim", "Наведение"],
    AimTargetAxis = ["Target {}", "Цель {}"],
    AimTargetInvalid = ["Target coordinates must be millimetres in the editable range.", "Координаты цели должны быть в миллиметрах в допустимом диапазоне."],
    CmdSetActiveCamera = ["Set active camera", "Сделать камеру активной"],
    CmdSetCameraProjection = ["Set camera projection", "Задать проекцию камеры"],
    CmdSetCameraLens = ["Set camera lens", "Задать объектив камеры"],
    CmdSetCameraLook = ["Set camera look", "Задать образ камеры"],
    CmdClearCameraLook = ["Clear camera look", "Сбросить образ камеры"],
    CmdSetCameraSize = ["Set camera frame size", "Задать размер кадра камеры"],
    SectionLens = ["Lens", "Объектив"],
    SectionLook = ["Look", "Образ"],
    LookOff = ["Off (optical only)", "Выкл. (только оптика)"],
    LookCurrent = ["Current: {}", "Текущий: {}"],
    LookHint = [
        "Visible in the final render and Adjust; the viewport stays optical.",
        "Виден в финальном рендере и Adjust; вьюпорт остаётся оптическим."
    ],
    LookInvalid = ["This camera look is outside the accepted range.", "Этот образ камеры вне допустимого диапазона."],
    LookTransmission = ["T-stop f/{} · transmission {}%", "Т-ступень f/{} · пропускание {}%"],
    LookProfileNatural = ["Natural", "Естественный"],
    LookProfileWarmPrint = ["Warm print", "Тёплая печать"],
    LookProfileCoolClear = ["Cool clear", "Холодный ясный"],
    LookProfileHighContrast = ["High contrast", "Высокий контраст"],
    LookProfileMutedMatte = ["Muted matte", "Мягкий матовый"],
    LookProfileMonochrome = ["Monochrome", "Монохром"],
    RenderCameraLook = ["Camera look: {}", "Образ камеры: {}"],
    RenderCameraLookOff = ["Camera look: off (optical only)", "Образ камеры: выкл. (только оптика)"],
    SectionCameraSize = ["Frame size", "Размер кадра"],
    CameraWidth = ["Width", "Ширина"],
    CameraHeight = ["Height", "Высота"],
    CameraSizeRange = ["A frame is 16 to 8192 pixels a side, at most 16 megapixels.", "Кадр — от 16 до 8192 пикселей по стороне, не более 16 мегапикселей."],
    LensFocalLength = ["Focal length", "Фокусное расстояние"],
    LensFocalRange = [
        "Focal length is 1 to 100000 mm; the vertical field of view stays 1° to 179°.",
        "Фокусное расстояние от 1 до 100000 мм; вертикальное поле зрения остаётся в пределах от 1° до 179°."
    ],
    LensFStop = ["F-stop", "Диафрагма"],
    LensSensor = ["Sensor height", "Высота сенсора"],
    LensFocus = ["Focus distance", "Дистанция фокуса"],
    DepthOfFieldPreview = ["Depth-of-field preview", "Предпросмотр глубины резкости"],
    DepthOfFieldLookThrough = [
        "Look through this camera to preview depth of field.",
        "Смотрите через эту камеру, чтобы увидеть глубину резкости."
    ],
    DepthOfFieldPerspective = [
        "Depth-of-field preview needs a perspective camera.",
        "Для предпросмотра глубины резкости нужна перспективная камера."
    ],
    DepthOfFieldPinhole = [
        "F-stop 0 is a pinhole and blurs nothing.",
        "Диафрагма f/0 — это пинхол, он ничего не размывает."
    ],
    DepthOfFieldRenderHint = [
        "The final render uses this lens now; the viewport previews the blur only with Depth-of-field preview.",
        "Итоговый рендер использует этот объектив сейчас; вьюпорт показывает размытие только с предпросмотром глубины резкости."
    ],
    DepthOfFieldEnablePreview = ["Turn on preview", "Включить предпросмотр"],
    FocusAuto = ["Auto-focus", "Автофокус"],
    SectionPresets = ["Camera presets", "Пресеты камер"],
    PresetSearch = ["Search presets", "Поиск пресетов"],
    PresetEmpty = ["No presets match.", "Пресеты не найдены."],
    PresetCustom = ["Custom", "Свои значения"],
    PresetCurrent = ["Current: {}", "Текущие: {}"],
    PresetSummary = ["{} mm · f/{} · {} mm sensor", "{} мм · f/{} · сенсор {} мм"],
    PresetInvalid = ["This camera preset is outside the camera's range.", "Этот пресет камеры вне допустимого диапазона."],
    FocusPick = ["Pick focus", "Указать фокус"],
    FocusPickHint = ["Click a surface in the viewport to set the focus.", "Щёлкните по поверхности во вьюпорте, чтобы задать фокус."],
    FocusCursor = ["Focus under cursor", "Фокус под курсором"],
    FocusCursorHint = [
        "Focus the surface under the pointer in the camera view; the F key does the same.",
        "Навести фокус на поверхность под курсором в виде из камеры; клавиша F делает то же."
    ],
    FocusNoSurface = ["No solid surface lies along the camera's path.", "На пути камеры нет твёрдой поверхности."],
    FocusDistance = ["Focus {}", "Фокус {}"],
    LensRange = [
        "F-stop 0 is a pinhole; sensor height is 1 to 1000 mm, focus 1 to 1000000 mm and the aperture radius stays at most 500 mm.",
        "Диафрагма 0 — пинхол; высота сенсора от 1 до 1000 мм, фокус от 1 до 1000000 мм, радиус диафрагмы не более 500 мм."
    ],
    LensOrthographic = [
        "An orthographic view has no focal length or f-stop.",
        "У ортогонального вида нет фокусного расстояния и диафрагмы."
    ],
    CmdSetLightParameters = ["Set light parameters", "Задать параметры света"],
    CmdSetLightIes = ["Set light photometry", "Задать фотометрию света"],
    CmdSetSceneEnvironment = ["Set scene environment", "Задать окружение сцены"],
    CmdCreateAssembly = ["Create assembly", "Создать сборку"],
    CmdInstantiatePrototype = ["Create from prototype", "Создать по прототипу"],
    CmdBuildSkillCard = ["Build from skill card", "Собрать по карточке навыка"],
    PrototypesTitle = ["Prototypes", "Прототипы"],
    SkillCardsTitle = ["Skill cards", "Карточки навыков"],
    SkillCardsEmpty = ["No skill cards are stored in this workspace.", "В рабочей области нет карточек навыков."],
    SkillCardsBuild = ["Build from card", "Собрать по карточке"],
    SkillCardsBuildHint = [
        "Build the referenced prototype with the card's materials and the workshop profile numbers as one undo entry.",
        "Собрать указанный прототип с материалами карточки и числами стандартов мастерской одним шагом отмены."
    ],
    SkillCardsMaterialMissing = ["Material missing from the catalogue.", "Материала нет в каталоге."],
    SkillCardsSummary = ["Prototype {} · materials: {}", "Прототип {} · материалов: {}"],
    PrototypesLibrary = ["Library", "Библиотека"],
    PrototypesNew = ["New", "Новый"],
    PrototypesDuplicate = ["Duplicate", "Сделать копию"],
    PrototypesDuplicateHint = ["Copy ready: edit and save it to the library.", "Копия готова: измените и сохраните в библиотеку."],
    PrototypesBuiltIn = ["built-in", "встроенный"],
    PrototypesBuiltInReadOnly = ["Built-in prototype is read-only: duplicate it to edit and save a copy.", "Встроенный прототип только для чтения: сделайте копию, чтобы изменить и сохранить."],
    PrototypesCard = ["Card", "Карточка"],
    PrototypesInstantiate = ["Create in scene", "Создать в сцене"],
    PrototypesInstantiateHint = ["Create the parts from this prototype and the chosen mechanism record as one undo entry.", "Создать детали по этому прототипу и выбранной записи механизма одним шагом отмены."],
    PrototypesMechanismRecord = ["{} record ({})", "Запись {} ({})"],
    PrototypesMechanismPickerTitle = ["Choose mechanism", "Выбрать механизм"],
    PrototypesMechanismPickerFor = ["Choose mechanism for {}", "Выбрать механизм для {}"],
    PrototypesMechanismPickerSearch = ["Search mechanism records", "Поиск записей механизма"],
    PrototypesMechanismPickerAll = ["All mechanism records", "Все записи механизма"],
    PrototypesMechanismPickerNoMatch = [
        "No mechanism record matches.",
        "Подходящих записей механизма нет."
    ],
    PrototypesMechanismPickerPreview = ["Preview", "Предпросмотр"],
    PrototypesMechanismPickerCount = ["{} records", "{} записей"],
    PrototypesMechanismPickerCountOne = ["{} record", "{} запись"],
    PrototypesChoose = ["Choose…", "Выбрать…"],
    PrototypesRecord = ["Record", "Запись"],
    PrototypesId = ["Id", "Идентификатор"],
    PrototypesName = ["Name", "Название"],
    PrototypesVersion = ["Version", "Версия"],
    PrototypesKind = ["Kind", "Вид"],
    PrototypesKindCase = ["Case", "Корпус"],
    PrototypesKindFitout = ["Fit-out", "Наполнение"],
    PrototypesKindAssembly = ["Assembly unit", "Узел"],
    PrototypesMechanismRole = ["Mechanism role", "Роль механизма"],
    PrototypesMechanismClass = ["Mechanism class", "Класс механизма"],
    PrototypesMechanismProperties = ["Mechanism properties (comma separated)", "Свойства механизма (через запятую)"],
    PrototypesParameters = ["Parameters", "Параметры"],
    PrototypesAddParameter = ["Add parameter", "Добавить параметр"],
    PrototypesRemove = ["Remove", "Удалить"],
    PrototypesDerived = ["Derived values (JSON)", "Производные значения (JSON)"],
    PrototypesSteps = ["Steps / parts (JSON)", "Шаги / детали (JSON)"],
    PrototypesSave = ["Save to library", "Сохранить в библиотеку"],
    PrototypesSaved = ["Saved to the workshop prototype library.", "Сохранено в библиотеку прототипов мастерской."],
    PrototypesInvalid = ["Prototype refused: {}", "Прототип отклонён: {}"],
    PrototypesRefused = ["Refused: {}", "Отказ: {}"],
    PrototypesStatusLabel = ["Status:", "Статус:"],
    PrototypesStatusIdle = ["Ready: choose a prototype and create it in the scene.", "Готово: выберите прототип и создайте его в сцене."],
    PrototypesTypeLength = ["Length", "Длина"],
    PrototypesTypeNumber = ["Number", "Число"],
    PrototypesTypeCount = ["Count", "Количество"],
    PrototypesTypeBool = ["Flag", "Флаг"],
    PrototypesTypeText = ["Text", "Текст"],
    PrototypesTypeItem = ["Catalogue record", "Запись каталога"],
    CmdCreateProduct = ["Create product frame", "Создать каркас изделия"],
    CreationNeedsProduct = ["Create a product first.", "Сначала создайте изделие."],
    CreationProductClosed = [
        "The product is closed; open it before adding a part.",
        "Изделие закрыто; откройте его, прежде чем добавлять деталь."
    ],
    CmdSetProductEnvelope = ["Set product frame size", "Задать габарит изделия"],
    CmdRename = ["Rename", "Переименовать"],
    CmdNameByGeometry = ["Name by geometry", "Назвать по геометрии"],
    CmdDelete = ["Delete", "Удалить"],
    CmdDeleteSelection = ["Delete selection", "Удалить выделение"],
    CmdDuplicate = ["Duplicate", "Дублировать"],
    CmdCreateArray = ["Create array", "Создать массив"],
    CmdSetArray = ["Set array", "Задать массив"],
    CmdConvertArrayToObjects = ["Convert to objects", "Преобразовать в объекты"],
    ToolArray = ["Array", "Массив"],
    GroupArrays = ["Arrays", "Массивы"],
    ArrayCounts = ["Counts", "Количество"],
    ArraySpacing = ["Spacing", "Шаг"],
    ArrayMode = ["Mode", "Режим"],
    ArrayModeCopies = ["Copies", "Копии"],
    ArrayModeLinked = ["Linked", "Связанные"],
    ArrayCountX = ["Count X", "Кол-во X"],
    ArrayCountY = ["Count Y", "Кол-во Y"],
    ArrayCountZ = ["Count Z", "Кол-во Z"],
    ArraySpacingX = ["Spacing X", "Шаг X"],
    ArraySpacingY = ["Spacing Y", "Шаг Y"],
    ArraySpacingZ = ["Spacing Z", "Шаг Z"],
    ArrayNeedsSource = [
        "Select an object to array, or an array to edit.",
        "Выберите объект для массива или существующий массив."
    ],
    ArrayStepCreate = [
        "Array: set counts and spacing, then Create; Esc closes the tool",
        "Массив: задайте количество и шаг, затем «Создать»; Esc закрывает инструмент"
    ],
    ArrayStepEdit = [
        "Array: edit counts and spacing, then Convert to objects; Esc closes the tool",
        "Массив: измените количество и шаг, затем «Преобразовать в объекты»; Esc закрывает инструмент"
    ],
    TreeFilterArray = ["Array", "Массив"],
    TreeBadgeArray = ["Array", "Массив"],
    ArraySource = ["Source", "Источник"],
    ArraySourceMissing = ["source is missing", "источник отсутствует"],
    ArrayCountRange = [
        "Array counts must be whole numbers from 1 to 512",
        "Количество должно быть целым числом от 1 до 512"
    ],
    SectionArray = ["Array", "Массив"],
    ArrayCreateHint = [
        "Repeat the selected object with counts and spacing",
        "Повторить выбранный объект с количеством и шагом"
    ],
    CmdGroup = ["Group", "Сгруппировать"],
    CmdUngroup = ["Ungroup", "Разгруппировать"],
    CmdReparent = ["Move to group", "Переместить в группу"],
    CmdDetach = ["Detach from the catalogue", "Отделить от каталога"],
    CmdInsertRecord = ["Insert from the catalogue", "Вставить из каталога"],
    CmdCreateFitting = ["Create fitting", "Создать фурнитуру"],
    FittingRecordHint = [
        "Choose a fitting, then click where it attaches",
        "Выберите фурнитуру и укажите место крепления"
    ],
    FittingNoRecords = ["The catalogue carries no fitting record.", "В каталоге нет записей фурнитуры."],
    CmdRelinkAsset = ["Use the catalogue item", "Использовать запись каталога"],
    InsertNoRecord = ["No record chosen", "Запись не выбрана"],
    FieldRecord = ["Record", "Запись"],
    InsertRecordHint = ["Choose a record, then click where it goes", "Выберите запись и укажите место"],
    InsertStatus = ["Placing {}", "Ставится {}"],
    InsertNothingToPlace = ["Choose a record of the catalogue first", "Сначала выберите запись каталога"],
    AttachFace = ["face", "плоскости"],
    ContactFloor = ["floor", "полу"],
    ContactWall = ["wall", "стене"],
    ContactCeiling = ["ceiling", "потолку"],
    ContactSurface = ["top surface", "верхней поверхности"],
    AttachEdge = ["edge", "торцу"],
    AttachNiche = ["niche", "нише"],
    AttachUnderside = ["underside", "нижней грани"],
    AttachFree = ["free placement", "свободное место"],
    InsertWrongSurface = [
        "This fitting attaches to a {}, not to a {}; point at a {}",
        "Эта фурнитура крепится к {}, а не к {}; укажите {}"
    ],
    InsertWrongHost = [
        "The class {} may not sit on {}.",
        "Класс {} не может стоять на {}."
    ],
    ToolMissingModel = ["Model", "Модель"],
    InsertPlacePhantom = ["Place the phantom", "Поставить фантом"],
    InsertWaitForModel = ["Wait for a model", "Ждать модель"],
    InsertMissingModel = [
        "{} has no model in the library; place the phantom or wait for a model",
        "У записи {} нет модели в библиотеке; поставьте фантом или ждите модель"
    ],
    InsertMissingModelRefused = [
        "{} has no model in the library, so nothing was placed",
        "У записи {} нет модели в библиотеке, поэтому ничего не поставлено"
    ],
    InsertNoNicheWalls = [
        "A niche fitting needs an opening with two walls",
        "Фурнитуре ниши нужен проём с двумя стенками"
    ],
    InsertNonOpposing = [
        "The contact plane does not oppose this surface normal; point at a face facing it",
        "Контактная плоскость не противоположна нормали поверхности; укажите встречную грань"
    ],
    // ── Interior asset library (N45) ─────────────────────────────────────────
    AssetLibraryTitle = ["Interior assets", "Предметы интерьера"],
    AssetNameHint = ["Asset name", "Название предмета"],
    AssetFolder = ["Folder", "Папка"],
    AssetFolderAll = ["All folders", "Все папки"],
    AssetSaveSelection = ["Save selection", "Сохранить выделение"],
    AssetSaveHint = ["Save the selected nodes as one origin-zero asset", "Сохранить выделенные узлы одним предметом от начала координат"],
    AssetSelectFirst = ["Select a node to save as an asset", "Выделите узел, чтобы сохранить его как предмет"],
    AssetEmpty = ["No interior assets in this folder", "В этой папке нет предметов интерьера"],
    AssetInsert = ["Insert", "Вставить"],
    AssetInsertHint = ["Arm the insertion tool with this asset", "Взять этот предмет для установки"],
    AssetPromote = ["Promote…", "В каталог…"],
    AssetPromoteHint = ["Create or link a catalogue record sharing this part", "Создать запись каталога с этой же моделью"],
    AssetLinked = ["Catalogue item {}", "Запись каталога {}"],
    AssetPromotePackage = ["Package", "Пакет"],
    AssetPromoteKind = ["Kind", "Вид"],
    AssetPromoteName = ["Name", "Название"],
    AssetPromoteSlug = ["Code", "Код"],
    AssetPromoteConfirm = ["Promote", "В каталог"],
    AssetPromoteCancel = ["Cancel", "Отмена"],
    AssetSaved = ["Saved `{}` to the interior library", "Предмет `{}` сохранён в библиотеку"],
    AssetPromoted = ["Promoted `{}` to catalogue item {}", "Предмет `{}` добавлен в каталог как {}"],
    AssetSaveFailed = ["The asset could not be saved: {}", "Не удалось сохранить предмет: {}"],
    AssetPromoteFailed = ["The asset could not be promoted: {}", "Не удалось добавить предмет в каталог: {}"],
    CmdPlace = ["Place", "Разместить"],
    CmdPlaceAtWorldZero = ["Place at world zero", "На начало мира"],
    CmdPlaceSelection = ["Place selection", "Разместить выделение"],
    CmdSetPivot = ["Set pivot", "Задать точку вращения"],
    CmdAddContactPlane = ["Add contact plane", "Добавить контактную плоскость"],
    CmdSetContactPlane = ["Set contact plane", "Задать контактную плоскость"],
    CmdRemoveContactPlane = ["Remove plane", "Удалить плоскость"],
    CmdPrimaryContactPlane = ["Set primary", "Сделать основной"],
    CmdClearContactPlane = ["Clear contact plane", "Убрать контактную плоскость"],
    CmdPlaceOnContact = ["Move to…", "Перенести…"],
    CmdDetachContact = ["Detach", "Открепить"],
    ContactPlanesTitle = ["Contact planes", "Контактные плоскости"],
    ContactHighlight = ["Highlight contact plane", "Подсвечивать контактную плоскость"],
    ContactPlaneLabel = ["Plane {}", "Плоскость {}"],
    ContactPlanePrimary = ["Primary", "Основная"],
    ContactAddFromFace = ["Add from face", "Добавить по грани"],
    ContactTargetPlane = ["Target plane", "Целевая плоскость"],
    ContactTargetValue = ["{} · {}", "{} · {}"],
    ContactNoPlanes = ["No contact planes", "Контактных плоскостей нет"],
    ContactPlanesHidden = ["Hidden behind geometry: {}", "Скрыты за геометрией: {}"],
    ContactPlaneFull = [
        "This body already carries the maximum number of contact planes",
        "У этого тела уже максимальное число контактных плоскостей"
    ],
    ContactPlaneAlreadyPrimary = [
        "This plane is already primary",
        "Эта плоскость уже основная"
    ],
    ContactPlaneArmed = [
        "Click a face to add a contact plane, Esc cancels",
        "Щёлкните по грани, чтобы добавить контактную плоскость; Esc отменяет"
    ],
    ContactHostArmed = [
        "Click to mate, Tab changes plane, Esc cancels",
        "Щёлкните, чтобы соединить; Tab меняет плоскость; Esc отменяет"
    ],
    ContactAttachNeedsPlane = [
        "Add a contact plane before moving to a target",
        "Сначала добавьте контактную плоскость, чтобы перенести на целевую"
    ],
    ContactPlanePickRefused = [
        "Point at the surface of the selected object",
        "Укажите поверхность выбранного объекта"
    ],
    ContactHostPickRefused = [
        "Point at a face that meets the contact plane",
        "Укажите грань, к которой прилегает контактная плоскость"
    ],
    GroupContact = ["Contact surface", "Контактная поверхность"],
    ContactNeedsSelection = [
        "Select a node to set its contact plane",
        "Выберите узел, чтобы задать его контактную плоскость"
    ],
    ContactClearNeedsPlane = [
        "Set a contact plane before clearing it",
        "Сначала задайте контактную плоскость, чтобы убрать её"
    ],
    ContactDetachNeedsHost = [
        "Move the node to a target plane before detaching it",
        "Сначала перенесите узел на целевую плоскость, чтобы открепить его"
    ],
    ContactStepCarry = [
        "Move to a face that meets the contact plane and click to mate, Esc cancels",
        "Поднесите предмет к встречной грани и щёлкните, чтобы соединить; Esc отменяет"
    ],
    ContactStepDrop = [
        "Click to mate, Esc cancels",
        "Щёлкните, чтобы соединить; Esc отменяет"
    ],
    ContactStepSlide = [
        "Slide the bound piece along the target plane; click to put it down, Esc cancels",
        "Перемещайте прикреплённый предмет по целевой плоскости; щёлкните, чтобы отпустить; Esc отменяет"
    ],
    ContactStepSpin = [
        "Turn the bound piece about its contact normal, Esc cancels",
        "Вращайте прикреплённый предмет вокруг его контактной нормали; Esc отменяет"
    ],
    ContactStepSpinLocked = [
        "A bound piece turns only about its contact normal",
        "Прикреплённый предмет вращается только вокруг своей контактной нормали"
    ],
    ContactConsider = ["Consider contact planes", "Учитывать контактные плоскости"],
    ContactConsiderHint = [
        "Snap and limit Move and Rotate with contact planes",
        "Привязывать и ограничивать перенос и вращение контактными плоскостями"
    ],
    ContactConsiderMove = [
        "Consider contact planes in Move",
        "Учитывать контактные плоскости при переносе"
    ],
    ContactConsiderRotate = [
        "Consider contact planes in Rotate",
        "Учитывать контактные плоскости при вращении"
    ],
    ToolMateContact = ["Mate by contact", "Сопрячь по контакту"],
    ContactMateSourceArmed = [
        "Pick a contact plane on the selected piece",
        "Укажите контактную плоскость выбранного предмета"
    ],
    ContactMateTargetArmed = [
        "Pick a contact plane on another piece; Tab cycles, Esc cancels",
        "Укажите контактную плоскость другого предмета; Tab переключает, Esc отменяет"
    ],
    ContactMatePickSource = [
        "Point at a contact plane of the selected piece",
        "Укажите контактную плоскость выбранного предмета"
    ],
    ContactMateNothing = [
        "No contact plane under the pointer",
        "Под указателем нет контактной плоскости"
    ],
    ContactMateSingle = [
        "Select one piece to mate by contact",
        "Выберите один предмет для сопряжения по контакту"
    ],
    ContactMateTarget = ["{} · {}", "{} · {}"],
    ContactStepNamed = ["{} — {} · {}", "{} — {} · {}"],
    ContactMagneticSnap = [
        "Snapped to {} · {}, Esc cancels",
        "Привязано к {} · {}, Esc отменяет"
    ],
    ContactMultiRefused = [
        "Contact planes snap one piece at a time; select one piece",
        "Контактные плоскости привязывают один предмет; выберите один предмет"
    ],
    CmdSetDecor = ["Place the material's picture", "Задать раскладку декора"],
    CmdSetTextureDirection = ["Set the texture direction", "Задать направление текстуры"],
    CmdSetMaterial = ["Assign material", "Назначить материал"],
    CmdSetMaterialSelection = ["Assign material to selection", "Назначить материал выделению"],
    CmdSetCutaway = ["Cut away from the camera", "Убирать со стороны камеры"],
    CmdCreateRoom = ["Create room shell", "Создать оболочку комнаты"],
    CmdCenterPivot = ["Center pivot", "Центрировать точку вращения"],
    CmdRebaseOrigin = ["Rebase origin", "Переякорить начало"],
    CmdSetProperty = ["Set property", "Задать свойство"],
    CmdSetProperties = ["Set properties", "Задать свойства"],
    CmdClearProperty = ["Clear property", "Очистить свойство"],
    CmdConvertToGroup = ["Convert to group", "Преобразовать в группу"],
    CmdMoveVertices = ["Move vertices", "Переместить вершины"],
    CmdCreatePrimitive = ["Create primitive", "Создать примитив"],
    CmdReplacePrimitive = ["Replace primitive parameters", "Заменить параметры примитива"],
    CmdCreateSweep = ["Create sweep", "Создать по траектории"],
    CmdSweepFromPaths = ["Sweep along a path", "Протянуть по траектории"],
    // The sweep mode's steps (F3): the bar reads one sentence per step from the arm, with the keys
    // that step takes, so a step a person meets is never one the bar forgot to name.
    SweepStepProfile = [
        "Sweep · pick the profile: a closed contour · Esc cancels",
        "Протяжка · укажите профиль — замкнутый контур · Esc — отмена"
    ],
    SweepStepPath = [
        "Sweep · pick the trajectory: a path · Esc cancels",
        "Протяжка · укажите траекторию — путь · Esc — отмена"
    ],
    SweepStepReady = [
        "Sweep · Enter or ✓ creates it · click another profile or path to replace · Esc cancels",
        "Протяжка · Enter или ✓ — создать · щёлкните другой профиль или путь, чтобы заменить · Esc — отмена"
    ],
    SweepNeedsProfile = [
        "Select a closed profile, then the trajectory it is swept along",
        "Выберите замкнутый профиль, затем траекторию, по которой его протянуть"
    ],
    SweepNeedsPath = ["Pick the trajectory path, or Esc to cancel", "Выберите траекторию — путь, или Esc, чтобы отменить"],
    SweepNotBuilt = [
        "The sweep could not be built from these drawings",
        "Протяжку из этих рисунков построить не удалось"
    ],
    SweepNote = ["Profile: {} · trajectory: {}", "Профиль: {} · траектория: {}"],
    SweepMarkedProfile = ["Profile", "Профиль"],
    SweepMarkedPath = ["Trajectory", "Траектория"],
    SweepStation = ["Station {}", "Станция {}"],
    SweepTwist = ["Twist", "Скрутка"],
    SweepEndCap = ["Capped", "С торцом"],
    SweepEndCollapse = ["Collapsed", "В точку"],
    CmdCreateLoft = ["Create loft", "Создать по сечениям"],
    CmdLoftFromPaths = ["Loft through sections", "Лофт по сечениям"],
    CmdSetLoftSection = ["Set loft section", "Заменить сечение лофта"],
    CmdAddLoftSection = ["Add loft section", "Добавить сечение лофта"],
    CmdRemoveLoftSection = ["Remove loft section", "Удалить сечение лофта"],
    CmdReorderLoftSections = ["Reorder loft sections", "Изменить порядок сечений"],
    CmdSetLoftEnds = ["Set loft ends", "Задать концы лофта"],
    LoftStepSections = [
        "Loft · pick closed sections in order, at least two · Esc cancels",
        "Лофт · выберите замкнутые сечения по порядку, не меньше двух · Esc — отмена"
    ],
    LoftStepReady = [
        "Loft · Enter or ✓ creates it · click another closed section to append · Esc cancels",
        "Лофт · Enter или ✓ — создать · щёлкните ещё одно замкнутое сечение, чтобы добавить · Esc — отмена"
    ],
    LoftNeedsSections = [
        "Select at least two closed section drawings",
        "Выберите не меньше двух замкнутых сечений"
    ],
    LoftNotBuilt = [
        "The loft could not be built from these sections",
        "Лофт из этих сечений построить не удалось"
    ],
    CmdCreatePlinth = ["Create plinth", "Создать цоколь"],
    CmdSetPlinthType = ["Change plinth type", "Сменить тип цоколя"],
    ToolPlinth = ["Plinth", "Цоколь"],
    PlinthPanelType = ["Panel", "Панельный"],
    PlinthProfileType = ["Profile", "Профильный"],
    PlinthHeight100 = ["Height 100 mm", "Высота 100 мм"],
    PlinthHeight120 = ["Height 120 mm", "Высота 120 мм"],
    PlinthHeight150 = ["Height 150 mm", "Высота 150 мм"],
    PlinthProfileRecord = ["Plastic plinth profile", "Профиль цоколя"],
    PlinthRefused = ["The plinth was refused: {}", "Цоколь отклонён: {}"],
    PlinthKind = ["Type", "Тип"],
    PlinthSection = ["Plinth", "Цоколь"],
    CmdSetSweepSection = ["Set sweep section", "Задать сечение по траектории"],
    CmdSetSweepGuide = ["Set sweep guide", "Задать направляющую по траектории"],
    CmdSetSweepScale = ["Set station scale", "Задать масштаб станции"],
    CmdSetSweepTwist = ["Set station twist", "Задать поворот станции"],
    CmdSetSweepOrientation = ["Set sweep angle", "Задать угол по траектории"],
    CmdSetSweepEnds = ["Set sweep ends", "Задать концы по траектории"],
    CmdCreateProfile = ["Create profile", "Создать профиль"],
    CmdSetProfileGuide = ["Set profile guide", "Задать направляющую профиля"],
    CmdSetProfileSection = ["Set section placement", "Задать положение сечения"],
    CmdSetProfileContour = ["Set section contour", "Задать контур сечения"],
    CmdSetProfileEnds = ["Set end treatment", "Задать обработку концов"],
    CmdSetProfileOrientation = ["Set tangent angle", "Задать угол к касательной"],
    CmdCreateExtrusion = ["Create extrusion", "Создать выдавливание"],
    CmdReplaceContour = ["Replace contour", "Заменить контур"],
    CmdExtrudeDrawing = ["Extrude drawing", "Выдавить контур"],
    CmdExtrudeArea = ["Extrude area", "Выдавить область"],
    CmdSetExtrusionHeight = ["Set extrusion height", "Задать высоту выдавливания"],
    CmdCreatePath = ["Create path", "Создать путь"],
    CmdReplacePath = ["Replace path", "Заменить путь"],
    CmdCollapseToMesh = ["Collapse to mesh", "Свернуть в сетку"],
    CmdCreateMesh = ["Create mesh object", "Создать объект-сетку"],
    CmdCreateConstructive = ["Create solid body", "Создать тело"],
    CmdSetBoolean = ["Set boolean", "Задать булеву операцию"],
    CmdSetToolMark = ["Set tool mark", "Пометить как инструмент"],
    FieldTool = ["Tool", "Инструмент"],
    CmdRemoveBoolean = ["Remove boolean", "Удалить булеву операцию"],
    CmdSetEdgeBanding = ["Set edge banding", "Задать кромку"],
    CmdSetEdgeBandingSelection = ["Assign edge banding to selection", "Назначить кромку выделению"],
    CmdClearEdgeBanding = ["Clear edge banding", "Убрать кромку"],
    CmdSetCornerBanding = ["Set corner banding", "Задать кромку угла"],
    CmdClearCornerBanding = ["Clear corner banding", "Убрать кромку угла"],
    CmdSetContourBanding = ["Set contour banding", "Задать кромку контура"],
    CmdClearContourBanding = ["Clear contour banding", "Убрать кромку контура"],
    CmdSetCornerFeature = ["Set corner feature", "Задать обработку угла"],
    CmdClearCornerFeature = ["Clear corner feature", "Убрать обработку угла"],
    CmdSetEdgeBow = ["Set edge bow", "Задать прогиб кромки"],
    CmdClearEdgeBow = ["Clear edge bow", "Убрать прогиб кромки"],
    CmdSetBevel = ["Set end bevel", "Задать скос торца"],
    CmdClearBevel = ["Clear end bevel", "Убрать скос торца"],
    CmdSetPanelBend = ["Bend panel", "Согнуть панель"],
    CmdClearPanelBend = ["Remove bend", "Убрать изгиб"],
    CmdSetEdgeProfile = ["Set end profile", "Задать профиль торца"],
    CmdClearEdgeProfile = ["Clear end profile", "Убрать профиль торца"],
    CmdAddMachining = ["Add machining", "Добавить обработку"],
    CmdCutPanelByContour = ["Cut the panel by contour", "Вырезать панель по контуру"],
    CutoutByContour = ["Cut by contour", "Вырезать по контуру"],
    CutoutByContourHint = [
        "Draw a closed contour on the panel face; Close or Enter cuts the panel",
        "Нарисуйте замкнутый контур на пласти панели; «Замкнуть» или Enter создаст вырез"
    ],
    CutoutNeedsOperation = ["This panel's class admits no cutout", "Класс панели не допускает вырез"],
    CutoutContourOpen = [
        "The cutout contour is open; close it to cut the panel",
        "Контур выреза не замкнут; замкните его, чтобы вырезать панель"
    ],
    CutoutNeedsPanelFace = ["Draw the cutout on the panel face", "Нарисуйте вырез на пласти панели"],
    CmdUpdateMachining = ["Update machining", "Изменить обработку"],
    CmdRemoveMachining = ["Remove machining", "Удалить обработку"],
    CmdMoveMachining = ["Move machining", "Переместить обработку"],
    CmdCreatePanel = ["Create panel", "Создать панель"],
    CmdCreateStandardPanel = ["Create standard panel", "Создать типовую панель"],
    CmdFillNiche = ["Fill a niche", "Заполнить нишу"],
    CmdCreateContourPanel = ["Create contour panel", "Создать панель по контуру"],
    CmdSetPanelOutline = ["Set panel outline", "Задать контур панели"],
    CmdBakePanelOutline = ["Bake panel outline into a contour", "Преобразовать контур панели в кривую"],
    CmdRenamePanel = ["Rename panel", "Переименовать панель"],
    CmdResizePanel = ["Resize panel", "Изменить размер панели"],
    CmdSetPanelMaterial = ["Set panel material", "Задать материал панели"],
    CmdSetPanelThickness = ["Set panel thickness", "Задать толщину панели"],
    CmdSetPanelTrim = ["Set an end trim", "Задать подрезку торца"],
    SectionEndTrims = ["End trims", "Подрезка торцов"],
    FillMountInset = ["Inset", "Вкладная"],
    FillMountOverlay = ["Overlay", "Накладная"],
    PanelTrimNotARectangle = [
        "Only a rectangular panel has four ends to trim.",
        "Подрезать торцы можно только у прямоугольной панели."
    ],
    RefusalPropertyKey = [
        "Type a single-word key that is not already used.",
        "Введите ключ одним словом, которого ещё нет."
    ],
    RefusalMaterialDecorOff = ["Turn on Decor first.", "Сначала включите декор."],
    RefusalMaterialReadOnly = [
        "Only a workshop record can be deleted.",
        "Удалить можно только запись мастерской."
    ],
    RefusalAssistantEmpty = ["Type a message first.", "Сначала введите сообщение."],
    RefusalAssistantNoCopy = ["Nothing to copy yet.", "Пока нечего копировать."],
    RefusalAssistantEndpoint = [
        "Enter the endpoint address first.",
        "Сначала введите адрес точки подключения."
    ],
    RefusalCameraNotLooking = [
        "Look from this camera before pinning it.",
        "Сначала посмотрите из этой камеры."
    ],
    RefusalBandingMissing = [
        "The banding material is not in the catalogue.",
        "Материал кромки отсутствует в каталоге."
    ],
    RefusalProductFrame = [
        "Fix the frame dimensions before creating.",
        "Исправьте размеры каркаса перед созданием."
    ],
    RefusalRenderNoPicture = ["Render a picture first.", "Сначала постройте изображение."],
    MaterialPickerFor = ["Choose material for {}", "Выбрать материал для {}"],
    MaterialPickerCount = ["{} materials", "{} материалов"],
    MaterialPickerCountOne = ["{} material", "{} материал"],
    MaterialSearch = ["Search materials", "Поиск материалов"],
    PanelMultiSelect = ["Select one part to edit it.", "Выберите одну деталь, чтобы её редактировать."],
    ShortcutsNoMatch = ["No shortcut matches.", "Подходящих клавиш нет."],
    ShortcutsCount = ["{} shortcuts", "{} клавиш"],
    ShortcutsSearch = ["Search shortcuts", "Поиск клавиш"],
    MaterialsGenerateTexture = ["Generate texture…", "Создать текстуру…"],
    MaterialsGenerateTextureHint = [
        "Draw a tileable procedural decor picture into the workspace texture library",
        "Нарисовать бесшовную процедурную картинку декора в библиотеку текстур"
    ],
    MaterialsGenerateHeading = ["Generate texture", "Создать текстуру"],
    MaterialsGenerateFamily = ["Family", "Семейство"],
    MaterialsGenerateFamilyWood = ["Wood", "Дерево"],
    MaterialsGenerateFamilyParquet = ["Parquet", "Паркет"],
    MaterialsGenerateFamilyLaminate = ["Laminate", "Ламинат"],
    MaterialsGenerateFamilyMarble = ["Marble", "Мрамор"],
    MaterialsGenerateFamilyCeramic = ["Ceramic", "Керамика"],
    MaterialsGenerateFamilyFruit = ["Fruit", "Фрукт"],
    MaterialsGenerateName = ["Name", "Имя"],
    MaterialsGenerateNameHint = ["name.png or folder/name.png under textures/", "имя.png или папка/имя.png в textures/"],
    MaterialsGenerateWidth = ["Width", "Ширина"],
    MaterialsGenerateHeight = ["Height", "Высота"],
    MaterialsGenerateTileWidth = ["Tile width", "Ширина листа"],
    MaterialsGenerateTileHeight = ["Tile height", "Высота листа"],
    MaterialsGenerateRepeat = ["Repeat", "Повтор"],
    MaterialsGenerateSeed = ["Seed", "Зерно"],
    MaterialsGenerateSeedHint = ["A whole number the generator starts from", "Целое число, с которого начинается узор"],
    MaterialsGenerateSeedInvalid = ["Seed must be a whole non-negative number.", "Зерно должно быть целым неотрицательным числом."],
    MaterialsGenerateColour = ["Colour", "Цвет"],
    MaterialsGenerateAccent = ["Accent", "Акцент"],
    MaterialsGenerateKnots = ["Knots", "Сучки"],
    MaterialsGenerateKnotScatter = ["Knot scatter", "Разброс сучков"],
    MaterialsGenerateKnotSize = ["Knot size", "Размер сучка"],
    MaterialsGeneratePlankAngle = ["Plank angle", "Угол доски"],
    MaterialsGeneratePlankWidth = ["Plank width", "Ширина доски"],
    MaterialsGeneratePlankLength = ["Plank length", "Длина доски"],
    MaterialsGenerateGrout = ["Grout", "Шов"],
    MaterialsGenerateAttach = ["Attach as decor", "Назначить декором"],
    MaterialsGenerateAttachHint = [
        "Write the generated picture into the editing Surface record's decor",
        "Записать созданную картинку в декор выбранного материала Surface"
    ],
    MaterialsGenerateAttachReason = [
        "Select a Surface material to attach a decor",
        "Выберите материал Surface, чтобы назначить декор"
    ],
    MaterialsGenerateWoodOnly = ["Wood family only", "Только для семейства «Дерево»"],
    MaterialsGenerateBoardsOnly = ["Parquet or laminate only", "Только для паркета или ламината"],
    MaterialsGenerateCeramicOnly = ["Ceramic only", "Только для керамики"],
    MaterialsGenerateDirection = ["Grain direction", "Направление волокна"],
    MaterialsGenerateConfirm = ["Generate", "Создать"],
    MaterialsGenerateNameReason = ["Name the generated file first", "Сначала укажите имя файла"],
    MaterialsGenerateNoWorkshop = [
        "This build has no workshop folder to write the texture into",
        "В этой сборке нет папки мастерской, куда записать текстуру"
    ],
    RefusalJointPatch = [
        "Only a straight run shares a contact patch.",
        "Пятно контакта есть только у прямого участка."
    ],
    UiActionOpenTarget = ["open {}", "открыть {}"],
    UiActionPressTarget = ["press {}", "нажать {}"],
    UiActionFocusTarget = ["focus {}", "фокус {}"],
    UiActionTypeTarget = ["type into {}: {}", "ввод в {}: {}"],
    UiActionSelectTarget = ["select {}", "выбрать {}"],
    UiActionRevealTarget = ["reveal {}", "показать {}"],
    UiActionHighlightTarget = ["highlight {}", "подсветить {}"],
    UiTargetMissing = [
        "No UI target with id `{}` is in the current snapshot; call `ui_inspect` and use an id it lists.",
        "Цели интерфейса с id `{}` нет в текущем снимке; вызовите `ui_inspect` и используйте id из него."
    ],
    UiTargetDisabled = [
        "UI target `{}` is disabled: {}",
        "Цель интерфейса `{}` недоступна: {}"
    ],
    UiTargetHidden = [
        "UI target `{}` is not visible now",
        "Цель интерфейса `{}` сейчас не видна"
    ],
    UiTargetCommandBound = [
        "`{}` changes the document through `{}`; dispatch that command explicitly through command_run or the interface",
        "`{}` меняет документ через `{}`; выполните эту команду явно через command_run или в интерфейсе"
    ],
    UiTargetNotPressable = [
        "UI target `{}` is registered but has no view-state action in this build",
        "Цель интерфейса `{}` зарегистрирована, но не имеет действия состояния вида в этой сборке"
    ],
    UiTargetUnsupported = [
        "UI target `{}` cannot be used by this action",
        "Цель интерфейса `{}` не поддерживает это действие"
    ],
    UiTargetTextTooLong = [
        "The text is too long: at most {} characters",
        "Слишком длинный текст: не более {} символов"
    ],
    UiSurfaceHeader = ["Window header", "Заголовок окна"],
    UiSurfaceViewport = ["Viewport", "Окно вида"],
    UiSurfaceRibbon = ["Ribbon", "Лента"],
    UiSurfaceHome = ["Home", "Главная"],
    UiSurfacePalette = ["Command palette", "Палитра команд"],
    UiSurfaceOperationCard = ["Operation card", "Карточка операции"],
    UiSurfaceMaterialPicker = ["Material picker", "Выбор материала"],
    UiSurfaceBandingPicker = ["Banding picker", "Выбор кромки"],
    UiSurfaceCutterPicker = ["Cutter picker", "Выбор фрезы"],
    UiSurfaceFastenerPicker = ["Fastener picker", "Выбор крепежа"],
    UiSurfaceProductCard = ["Product frame card", "Карточка корпуса изделия"],
    UiSurfaceStatusBar = ["Status bar", "Строка состояния"],
    UiSurfaceDialog = ["Confirmation", "Подтверждение"],
}

impl Message {
    /// "1 point / 2 points / 5 points", a counted message the tests exercise.
    pub const fn test_points(n: usize) -> crate::Counted {
        Self::counted(n, Self::TestPointOne, Self::TestPointFew, Self::TestPointMany)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_russian_table_names_the_pivot_point_and_never_the_old_word() {
        for message in Message::ALL {
            let russian = message.text(Lang::Ru);
            assert!(!russian.to_lowercase().contains("пивот"), "{message:?}: {russian}");
        }
        assert_eq!(Message::Pivot.text(Lang::Ru), "Точка вращения");
        assert_eq!(Message::Pivot.text(Lang::En), "Pivot");
    }

    #[test]
    fn the_show_material_refusals_read_in_english_and_russian() {
        assert_eq!(Message::MaterialShowNoSelector.text(Lang::En), "Name a material by id or exact name.");
        assert_eq!(Message::MaterialShowNoSelector.text(Lang::Ru), "Укажите материал по номеру или точному имени.");
        assert_eq!(
            Message::MaterialShowMissingId.with(Lang::En, ["999".to_owned()]),
            "No material with id 999 is in the library."
        );
        assert_eq!(
            Message::MaterialShowMissingId.with(Lang::Ru, ["999".to_owned()]),
            "В библиотеке нет материала с номером 999."
        );
        assert_eq!(
            Message::MaterialShowMissingName.with(Lang::En, ["Oak".to_owned()]),
            "No material is named \"Oak\" in the library."
        );
        assert_eq!(
            Message::MaterialShowMissingName.with(Lang::Ru, ["Oak".to_owned()]),
            "В библиотеке нет материала с именем «Oak»."
        );
        assert_eq!(
            Message::MaterialShowAmbiguousName.with(Lang::En, ["Oak".to_owned(), "3, 8".to_owned()]),
            "More than one material is named \"Oak\" (ids 3, 8); name the material by id."
        );
        assert_eq!(
            Message::MaterialShowAmbiguousName.with(Lang::Ru, ["Oak".to_owned(), "3, 8".to_owned()]),
            "Несколько материалов называются «Oak» (номера 3, 8); укажите материал по номеру."
        );
    }
}
