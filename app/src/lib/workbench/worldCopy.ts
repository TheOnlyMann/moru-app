import type { Locale } from './ipc';

export type WorldKind = 'sign' | 'hanging_sign' | 'book_page' | 'display_text' | 'item_name' | 'item_lore' | 'language';
export type WorldField = { id: string; kind: WorldKind; part: number | null; source: string };
export type WorldScan = {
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
