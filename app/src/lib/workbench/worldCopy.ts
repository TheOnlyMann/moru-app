import type { Locale } from './ipc';
import type { WorldPreview } from './worldPreview';

export type WorldKind = 'sign' | 'hanging_sign' | 'book_page' | 'display_text' | 'item_name' | 'item_lore' | 'language';
export type WorldField = { id: string; kind: WorldKind; part: number | null; source: string };
export type WorldScan = {
  preview?: WorldPreview;
  data_version?: number;
  world: string;
  digest: string;
  regions: number;
  chunks: number;
  unsupported: { compression: number; external: boolean; count: number }[];
  fields: WorldField[];
  empty_entities: string[];
  pack: {
    options: { source: string; target: string; force: boolean };
    existing: boolean;
    input: string | null;
    destination: string;
    fallback: boolean;
    contexts: Record<string, string[]>;
    references: Record<string, number>;
    missing: string[];
    extracted: number;
  } | null;
};
export type WorldChange = { id: string; text: string };
export type WorldProposal = { changes: WorldChange[]; provider_error: string | null };

export type WorldReviewRow = { field: WorldField; value: string; hasSuggestion: boolean; checked: boolean };

export function worldReviewRows(world: WorldScan, proposal: WorldProposal | null): WorldReviewRow[] {
  const suggestions = new Map(proposal?.changes.map(({ id, text }) => [id, text]));
  const force = world.pack?.options.force ?? false;
  return world.fields.map((field) => {
    const hasSuggestion = suggestions.has(field.id);
    return { field, value: suggestions.get(field.id) ?? '', hasSuggestion, checked: force && hasSuggestion };
  });
}

export function isEdited(row: WorldReviewRow) {
  return Boolean(row.value.trim()) && row.value !== row.field.source;
}

export function worldChanges(world: WorldScan, proposal: WorldProposal | null, rows: WorldReviewRow[]): WorldChange[] | null {
  const changes = rows.filter((row) => row.checked && isEdited(row))
    .map(({ field, value }) => ({ id: field.id, text: value }));
  // Only manual extraction may intentionally create a source pack without translations.
  return changes.length || (proposal === null && world.pack?.extracted) ? changes : null;
}

const index = { ko: 0, en: 1, ja: 2, 'zh-CN': 3 } as const;
const words = {
  gameCheck: ['게임에서 확인', 'Check in Minecraft', 'ゲームで確認', '在游戏中检查'],
  gameHelp: ['같은 버전과 팩을 쓰는 테스트 월드에서 치트를 켜고 명령을 실행하세요. 책을 열거나 표지판을 설치해 확인하세요. 현재 번역과 원래 글꼴만 사용하며 클릭 동작은 제외해요.', 'Use a test world with commands enabled, the same version and pack. Open the book or place the sign. Uses the translation and original fonts without click actions.', '同じバージョンとパックのテストワールドでチートを有効にして実行してください。本を開くか看板を設置して確認します。クリック操作は含みません。', '在相同版本和资源包的测试世界中启用作弊并执行命令。打开书或放置告示牌进行检查。使用译文和原字体，不含点击操作。'],
  longCommand: ['채팅 길이 제한을 넘습니다. 아래 한 줄을 함수 파일에 넣고 플레이어로 실행하세요.', 'Too long for chat. Put this line in a function and run it as the player.', 'チャットの上限を超えます。この行を関数に入れ、プレイヤーとして実行してください。', '超出聊天长度限制。将此行放在函数文件中，以玩家身份执行。'],
  gameUnavailable: ['동적 내용이나 형식 제한으로 검수용 명령을 만들 수 없어요.', 'Dynamic text or format limits prevent making a sample.', '動的な内容または形式の制限によりコマンドを作成できません。', '动态内容或格式限制导致无法生成命令。'],
  preview: ['미리보기', 'Preview', 'プレビュー', '预览'],
  front: ['앞면', 'Front', '表', '正面'],
  back: ['뒷면', 'Back', '裏', '背面'],
  lines: ['줄', 'lines', '行', '行'],
  fontPreview: ['글꼴 미리보기', 'Font preview', 'フォントプレビュー', '字体预览'],
  fontAlert: ['한글 글꼴 확인', 'Check Hangul support', 'ハングルの表示を確認', '检查韩文支持'],
  nextAlert: ['다음 경고 보기', 'Next warning', '次の警告', '下一条警告'],
  missingGlyphs: ['글꼴에 없는 문자', 'Missing glyphs', '未収録の文字', '缺失字符'],
  unknownGlyphs: ['지원 여부 미확인', 'Unverified glyphs', '表示未確認の文字', '未确认支持的字符'],
  clientFont: ['설치된 글꼴', 'Installed font', 'インストール済みフォント', '已安装字体'],
  otherVersion: ['월드와 다른 버전', 'Different from world version', 'ワールドと異なるバージョン', '与世界版本不同'],
  estimatedFont: ['클라이언트 글꼴 없음 · 기본 글꼴 폭 추정', 'Client fonts unavailable · estimated default widths', 'クライアントのフォントなし · 幅は概算', '未找到客户端字体 · 估算默认宽度'],
  addFallback: ['출력 팩에서 빠진 글자에 기본 글꼴 사용', 'Use default for missing glyphs in output pack', '出力パックの不足文字に標準フォントを使用', '在输出包中用默认字体补全缺字'],
  sharedFont: ['기존 문자와 아이콘은 유지됩니다. 이 글꼴을 쓰는 모든 위치에 적용됩니다.', 'Keeps existing glyphs and icons. Applies everywhere this font is used.', '既存の文字とアイコンを維持し、このフォントの全使用箇所に適用します。', '保留已有字符和图标。对使用该字体的所有位置生效。'],
  fontChanges: ['보완할 글꼴', 'Font fallbacks', '補完するフォント', '补全字体'],
  simulateDefault: ['번역문을 기본 글꼴로 비교 (저장 안 됨)', 'Compare with default font (preview only)', '訳文を標準フォントで比較（保存なし）', '使用默认字体对比译文（仅预览）'],
  tooLarge: ['표시 영역을 넘습니다. 문구를 줄이거나 줄바꿈을 확인하세요.', 'Text exceeds the available space. Shorten it or check line breaks.', '表示範囲を超えています。文字数や改行を確認してください。', '文字超出显示区域，请缩短文字或检查换行。'],
  previewNote: ['현재 입력과 선택한 주변 번역을 함께 표시해요. 게임의 줄바꿈과 저장 시 길이 검사는 다를 수 있어요.', 'Shows this draft and selected neighbors. In-game wrapping and save limits may differ.', '入力中の文と選択済みの訳文を表示します。ゲームの改行や保存時の判定と異なる場合があります。', '显示当前草稿和已选的相邻译文。游戏换行和保存检查可能不同。'],
  dynamicPreview: ['동적 문구 또는 긴 내용은 일부만 표시해요.', 'Dynamic or long content is shown in part.', '動的な文や長い文は一部のみ表示します。', '动态文本或长文本仅显示部分内容。'],
  partialPreview: ['미리보기 용량 제한으로 일부 문구나 글꼴을 생략했어요.', 'Some text or fonts exceeded the preview budget.', '容量制限のため一部の文やフォントを省略しました。', '预览容量有限，已省略部分文本或字体。'],
  externalPack: ['외부 ZIP 우선 사용 (선택 사항)', 'Prefer an external ZIP (optional)', '外部 ZIP を優先（任意）', '优先使用外部 ZIP（可选）'],
  chooseZip: ['월드 폴더를 고른 다음 팩 ZIP을 선택하세요.', 'Choose the pack ZIP after selecting the world folder.', 'ワールドの次にパック ZIP を選択します。', '选择世界后再选择资源包 ZIP。'],
  dedup: ['동일 원문 처리', 'Duplicate text', '同じ原文の処理', '重复文本'],
  global: ['전체 공유', 'Share globally', 'すべて共有', '全局共享'],
  context: ['같은 문맥에서 공유', 'Share by context', '同じ文脈で共有', '按上下文共享'],
  none: ['각각 분리', 'Keep separate', '個別に翻訳', '分别翻译'],
  packPrivacy: ['모델에 문구, 위치 좌표, 함수 이름과 호출 관계를 보내요. 보낼 권한을 확인해 주세요.', 'The model receives text, coordinates, function names and callers. Confirm you have permission to send them.', 'テキスト・座標・関数名・呼び出し関係をモデルへ送信します。権限を確認してください。', '将向模型发送文本、坐标、函数名和调用关系。请确认有权发送。'],
  packLocal: ['원본 월드와 ZIP은 그대로 둬요. 파일 전체는 모델에 보내지 않아요.', 'The original save and ZIP stay intact. Whole files are never sent to a model.', '元のワールドと ZIP は変更せず、ファイル全体はモデルに送信しません。', '保留原始世界和 ZIP，不向模型发送整个文件。'],
  modelReview: ['모든 페이지의 번역 제안을 미리 선택했어요. 제외할 문구는 선택을 해제하세요.', 'Suggestions on all pages are selected by default. Uncheck any you want to exclude.', '全ページの翻訳候補を選択済みです。除外する項目のチェックを外してください。', '已默认选中所有页面的翻译建议。请取消选中要排除的条目。'],
  sourceOnly: ['번역 없이 원문 팩과 복사본 만들기', 'Create source pack and copy without translations', '翻訳せずに原文パックとコピーを作成', '仅生成原文资源包和世界副本'],
  packReview: ['팩에 적용할 번역을 골라 주세요.', 'Choose translations for the pack.', 'パックに適用する翻訳を選んでください。', '请选择要应用到资源包的译文。'],
  pack: ['리소스팩 번역', 'Translate resource pack', 'リソースパックを翻訳', '翻译资源包'],
  packOnly: ['월드와 키를 대조하고 resources.zip만 새 폴더에 저장해요.', 'Check world references and save only resources.zip in a new folder.', 'ワールドのキーを照合し、新しいフォルダーに resources.zip のみ保存します。', '核对世界引用，仅在新文件夹中保存 resources.zip。'],
  extract: ['월드 사본에 새 키를 넣고 기존 팩과 합쳐요. 선택하지 않은 문구도 원문으로 팩에 들어가요.', 'Create a world copy with new keys and merge its pack. Unselected literals keep their source text in the pack.', 'コピーにキーを追加してパックを統合します。未選択の文は原文で収録します。', '在世界副本中添加键并合并资源包。未选的文本保留原文。'],
  language: ['언어 키', 'Language key', '言語キー', '语言键'],
  references: ['확인된 참조', 'Verified references', '確認した参照', '已确认的引用'],
  extracted: ['새로 추출한 키', 'Extracted keys', '抽出したキー', '提取的键'],
  missing: ['원문 파일에 없는 참조', 'References absent from source locale', '原文にない参照', '源语言中缺少的引用'],
  emptyRegions: ['건너뛴 빈 엔티티 리전', 'Empty entity regions skipped', 'スキップした空のエンティティリージョン', '跳过的空实体区域'],
  savePack: ['출력 폴더 고르고 팩 저장', 'Choose output folder and save pack', '保存先を選んでパックを保存', '选择输出文件夹并保存资源包'],
  savedPack: ['리소스팩을 저장했어요.', 'Resource pack saved.', 'リソースパックを保存しました。', '资源包已保存。'],
  savingPack: ['리소스팩 저장 중', 'Saving resource pack', 'リソースパックを保存中', '正在保存资源包'],
  'world-pack-missing': ['resources.zip이 없어요. Force Extraction을 켜고 다시 열어 주세요.', 'No resources.zip. Enable Force Extraction and reopen the world.', 'resources.zip がありません。Force Extraction を有効にして開き直してください。', '找不到 resources.zip。请启用 Force Extraction 并重新打开。'],
  'world-pack-version': ['Java 1.16 이상 월드를 선택해 주세요.', 'Choose a Java 1.16 or newer world.', 'Java 1.16 以降のワールドを選んでください。', '请选择 Java 1.16 或更新版本的世界。'],
  'world-pack-invalid': ['팩 형식과 중복 키를 확인해 주세요.', 'Check the pack format and conflicting keys.', 'パックの形式とキーの重複を確認してください。', '请检查资源包格式和冲突的键。'],
  choose: ['월드 폴더 고르기', 'Choose world folder', 'ワールドフォルダーを選択', '选择世界文件夹'],
  closed: ['마인크래프트에서 닫은 Java 월드 폴더를 골라 주세요.', 'Close the Java world in Minecraft before selecting its folder.', 'Minecraft で閉じた Java 版ワールドのフォルダーを選んでください。', '请先在 Minecraft 中关闭 Java 版世界，再选择其文件夹。'],
  commands: ['엔티티 이름 · 클릭 메시지 · 명령 블록 · 데이터팩 함수와 매크로 (폴더 및 ZIP)', 'Entity names · click messages · command blocks · datapack functions and macros (folder or ZIP)', 'エンティティ名・クリック時のメッセージ・コマンドブロック・データパックの関数とマクロ（フォルダー・ZIP）', '实体名称 · 点击消息 · 命令方块 · 数据包函数和宏（文件夹或 ZIP）'],
  scope: ['표지판 · 독서대의 책 · 디스플레이와 액자', 'Signs · lectern books · displays and item frames', '看板・書見台の本・ディスプレイと額縁', '告示牌 · 讲台书籍 · 展示实体和物品展示框'],
  local: ['원본은 그대로 두고 복사본만 저장해요. 월드 파일은 업로드하지 않아요.', 'Only the copy is edited. World files are never uploaded.', '変更するのはコピーだけです。ワールドのファイルはアップロードしません。', '只修改副本，不上传世界文件。'],
  scan: ['월드 읽는 중', 'Reading world', 'ワールドを読み込み中', '正在读取世界'],
  regions: ['리전 파일', 'Region files', 'リージョンファイル', '区域文件'],
  chunks: ['청크', 'Chunks', 'チャンク', '区块'],
  empty: ['번역할 수 있는 월드 문구가 없어요.', 'No supported world text found.', '翻訳できるワールドのテキストが見つかりません。', '未找到可翻译的世界文本。'],
  unsupported: ['지원하지 않는 청크는 그대로 복사해요.', 'Unsupported chunks are copied unchanged.', '未対応のチャンクはそのままコピーします。', '不支持的区块将原样复制。'],
  external: ['외부 청크', 'External chunk', '外部チャンク', '外部区块'],
  compression: ['미지원 압축 방식', 'Unsupported compression', '未対応の圧縮方式', '不支持的压缩方式'],
  translate: ['월드 문구 번역', 'Translate world text', 'ワールドの文言を翻訳', '翻译世界文本'],
  manual: ['직접 고치기', 'Edit without a model', 'モデルを使わず編集', '不使用模型，手动编辑'],
  translating: ['월드 문구 번역 중', 'Translating world text', 'ワールドの文言を翻訳中', '正在翻译世界文本'],
  privacy: ['찾은 문구만 모델로 보내요. 이 문구를 보낼 권한이 있는지 확인해 주세요.', 'Only detected text is sent. Make sure you have permission to send it to this model.', '検出したテキストだけを送信します。このモデルへの送信が許可されていることを確認してください。', '仅发送检测到的文本。请确认你有权将这些文本发送给此模型。'],
  review: ['복사본에 넣을 번역을 골라 주세요.', 'Choose which translations to apply to the copy.', 'コピーに反映する翻訳を選んでください。', '请选择要应用到副本的译文。'],
  noProposal: ['번역 제안 없음 · 직접 입력 가능', 'No suggestion · edit manually', '翻訳候補なし・手動入力可', '无翻译建议 · 可手动输入'],
  noProposals: ['쓸 수 있는 번역 제안이 없어요. 다시 시도하거나 번역문을 직접 넣어 주세요.', 'No usable suggestions. Try again or enter translations manually.', '使える翻訳候補がありません。再試行するか、翻訳を手動で入力してください。', '没有可用的翻译建议。请重试或手动输入译文。'],
  providerError: ['모델 응답을 끝까지 받지 못했어요.', 'The model did not finish responding.', 'モデルの応答を最後まで受信できませんでした。', '未收到模型的完整响应。'],
  sign: ['표지판', 'Sign', '看板', '告示牌'],
  hanging_sign: ['매다는 표지판', 'Hanging sign', '吊り看板', '悬挂式告示牌'],
  book_page: ['독서대 책 페이지', 'Lectern book page', '書見台の本のページ', '讲台书页'],
  display_text: ['디스플레이 문구', 'Display text', 'ディスプレイのテキスト', '展示文本'],
  item_name: ['표시 이름', 'Displayed name', '表示名', '显示名称'],
  item_lore: ['아이템 설명', 'Item lore', 'アイテムの説明', '物品描述'],
  destination: ['출력 폴더 고르고 복사본 만들기', 'Choose output folder and create copy', '保存先を選んでコピーを作成', '选择输出文件夹并创建副本'],
  copying: ['월드 복사본 만드는 중', 'Creating world copy', 'ワールドのコピーを作成中', '正在创建世界副本'],
  done: ['월드 복사본을 만들었어요.', 'World copy created.', 'ワールドのコピーを作成しました。', '世界副本已创建。'],
  'world-invalid': ['Java 월드 폴더의 level.dat를 확인해 주세요.', 'Choose a Java world folder with a valid level.dat.', '有効な level.dat のある Java 版ワールドのフォルダーを選んでください。', '请选择包含有效 level.dat 的 Java 版世界文件夹。'],
  'world-open': ['월드를 사용 중이에요. 마인크래프트를 닫고 다시 시도해 주세요.', 'The world is in use. Close Minecraft and try again.', 'ワールドは使用中です。Minecraft を閉じて再試行してください。', '世界正在使用中。请关闭 Minecraft 后重试。'],
  'world-lock-format': ['이 세션 잠금으로는 닫힌 상태를 확인할 수 없어요. 게임을 닫고 다른 위치에 푼 백업을 골라 주세요.', 'This session lock cannot verify that the world is closed. Close Minecraft and select an extracted backup.', 'このセッションロックではワールドが閉じているか確認できません。Minecraft を閉じ、展開したバックアップを選んでください。', '此会话锁无法确认世界已关闭。请关闭 Minecraft 并选择解压后的备份。'],
  'world-changed': ['월드가 바뀌었어요. 월드 폴더를 다시 골라 주세요.', 'The world changed. Choose its folder again.', 'ワールドが変更されました。フォルダーを選び直してください。', '世界已更改，请重新选择其文件夹。'],
  'world-destination': ['월드 밖에 있는 폴더를 골라 주세요. 같은 이름의 복사본은 덮어쓰지 않아요.', 'Choose a folder outside any world. An existing copy will not be replaced.', 'ワールドの外にあるフォルダーを選んでください。同名のコピーは上書きしません。', '请选择世界之外的文件夹。不会覆盖同名副本。'],
  'world-limit': ['월드 크기나 문구 수가 지원 한도를 넘었어요.', 'This world exceeds the supported size or text limit.', 'ワールドのサイズまたはテキスト数が上限を超えています。', '该世界超出了支持的大小或文本数量限制。'],
  'world-text': ['문구를 읽을 수 없거나 줄 길이, 쪽 크기, 서식이 맞지 않아요.', 'A field could not be read, or its length or formatting is invalid.', '読み込めない文言があるか、長さ・ページサイズ・書式が不正です。', '无法读取部分文本，或文本的长度、页面大小、格式有误。'],
  'world-model': ['번역 모델이 바뀌었어요. 사용할 모델을 확인해 주세요.', 'The translation model changed. Check the model before continuing.', '翻訳モデルが変わりました。使用するモデルを確認してください。', '翻译模型已更改，请确认要使用的模型。'],
} satisfies Record<string, readonly [string, string, string, string]>;

export function worldText(locale: Locale) {
  return Object.fromEntries(Object.entries(words).map(([key, values]) => [key, values[index[locale]]])) as Record<keyof typeof words, string>;
}

export const maxUnits: Record<WorldKind, number> = {
  sign: 90, hanging_sign: 60, book_page: 1024, display_text: 2048, item_name: 256, item_lore: 256, language: 8192,
};
