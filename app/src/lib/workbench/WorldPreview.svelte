<script lang="ts">
  import { BookOpen, Signpost, Type } from '@lucide/svelte';
  import { drawPreview, gameSample, layout, type FontLookup, type Surface } from './worldPreview';
  import type { WorldReviewRow, worldText } from './worldCopy';

  let { surfaces, rows, active, version, lookup, sourceLookup, fonts, editable, toggleFont, locked,
    client, t, sourceLabel, targetLabel, previous, next, initial }: {
    surfaces: Surface[]; rows: Map<string, WorldReviewRow>; active: string; version: number; lookup: FontLookup;
    client?: { name: string; data_version: number } | null;
    sourceLookup: FontLookup; fonts: string[]; editable: string[]; toggleFont: (id: string) => void; locked: boolean;
    t: ReturnType<typeof worldText>; sourceLabel: string; targetLabel: string;
    previous: string; next: string; initial: number;
  } = $props();

  let position = $state<number | null>(null);
  let index = $derived(position ?? initial);
  let face = $derived(surfaces[index]!);
  let defaultOnly = $state(false);
  let usedFonts = $derived([...new Set(face.runs.flatMap((run) => run.font ? [run.font] : []))]);
  let source = $derived(layout(face, rows, active, sourceLookup, true));
  let target = $derived(layout(face, rows, active, lookup, false, defaultOnly));
  let sample = $derived(gameSample(face, rows, active, version));
  function summary(view: ReturnType<typeof layout>) {
    return view.book ? `${view.lines.length} / 14 ${t.lines} · ${view.widest} / 114 px`
      : view.sign ? `${view.widest} / ${view.limit} px` : `${view.widest} px`;
  }
</script>

<div class="proof stack">
  <div class="actions justify-between">
    <strong class="actions">
      {#if target.book}<BookOpen size={16} />{t.book_page} · {face.part}
      {:else if target.sign}<Signpost size={16} />{t[face.kind]} · {face.part === 2 ? t.back : t.front}
      {:else}<Type size={16} />{t.fontPreview}{/if}
    </strong>
    {#if surfaces.length > 1}
      <div class="actions">
        <button class="control quiet" type="button" disabled={index === 0} onclick={() => position = index - 1}>{previous}</button>
        <span class="mono">{index + 1} / {surfaces.length}</span>
        <button class="control quiet" type="button" disabled={index + 1 === surfaces.length} onclick={() => position = index + 1}>{next}</button>
      </div>
    {/if}
  </div>
  <div class="actions justify-between">
    {#if client}
      <span class="factline">{t.clientFont} · Java {client.name}{#if client.data_version !== version} · {t.otherVersion}{/if}</span>
    {:else}
      <span class="warning-text">{t.estimatedFont}</span>
    {/if}
    {#if usedFonts.length}
      <label class="actions"><input type="checkbox" bind:checked={defaultOnly} />{t.simulateDefault}</label>
    {/if}
  </div>
  {#each usedFonts as font}
    <div class="actions justify-between">
      <code class="mono">{font}</code>
      {#if editable.includes(font)}
        <label class="actions">
          <input type="checkbox" checked={fonts.includes(font)} disabled={locked}
            onchange={() => { defaultOnly = false; toggleFont(font); }} />
          {t.addFallback}
        </label>
      {/if}
    </div>
  {/each}
  {#if usedFonts.some((font) => editable.includes(font))}
    <p class="factline">{t.sharedFont}</p>
  {/if}
  <div class="proofs">
    {#each [source, target] as view, i}
      {@const caption = i ? targetLabel : sourceLabel}
      {@const description = view.lines.map((line) => line.letters.map((g) => g.char).join('')).join('\n')}
      <figure>
        <figcaption class="actions justify-between">
          <span>{caption}</span><span class="mono" class:danger-text={view.overflow}>{summary(view)}</span>
        </figcaption>
        <div class="sheet" class:book={view.book} class:sign={view.sign} class:hanging={face.kind === 'hanging_sign'}>
          <canvas aria-label={caption + ' · ' + description} {@attach (node) => { drawPreview(node, view); }}>{description}</canvas>
        </div>
      </figure>
    {/each}
  </div>
  <div class="feedback" role="status">
    {#if target.overflow}<p class="danger-text">{t.tooLarge}</p>{/if}
    {#if target.missing.length}<p class="danger-text">{t.missingGlyphs} · {target.missing.slice(0, 20).join(' ')}</p>{/if}
    {#if target.uncertain.length}<p class="warning-text">{t.unknownGlyphs} · {target.uncertain.slice(0, 20).join(' ')}</p>{/if}
    {#if target.dynamic}<p class="warning-text">{t.dynamicPreview}</p>{/if}
  </div>
  <p class="factline">{t.previewNote}</p>
  {#if target.book || target.sign}
    <details class="detail-text">
      <summary>{t.gameCheck}</summary>
      {#if sample}
        <p>{t.gameHelp}</p>
        {#if sample.length > 256}<p class="warning-text">{t.longCommand}</p>{/if}
        <textarea class="field mono" aria-label={t.gameCheck} rows="3" readonly
          value={sample.length > 256 ? sample.slice(1) : sample} onfocus={(e) => e.currentTarget.select()}></textarea>
      {:else}<p>{t.gameUnavailable}</p>{/if}
    </details>
  {/if}
</div>

<style>
  .proof { padding: 12px; margin: 10px 12px 0; border: 1px solid var(--line); border-radius: var(--radius-pop); background: var(--bg-deep); font-size: var(--text-sm); }
  details textarea { width: 100%; resize: vertical; margin-top: 6px; }
  summary { cursor: pointer; color: var(--cream); }
  .proof code { overflow-wrap: anywhere; color: var(--cream); }
  .proofs { display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); gap: 16px; }
  figure { min-width: 0; margin: 0; }
  figcaption { font-size: var(--text-xs); color: var(--fg-muted); margin-bottom: 10px; }
  .sheet { width: fit-content; max-width: 100%; margin: 0 auto; background: #eee8d9; border: 2px solid #c1b9ac; padding: 6px; }
  canvas { display: block; max-width: 100%; height: auto; image-rendering: pixelated; }
  .book { padding: 20px 14px 22px 20px; background: linear-gradient(90deg,#b89760,#f2dfb6 7%,#fff4d6 92%,#ebd4a6); border: 4px solid #845136; border-radius: 4px 10px 10px 4px; box-shadow: inset 0 -6px #cab38a, inset 0 -8px #fff1cc; }
  .sign { padding: 9px 12px; border: 3px solid #8d602e; background: repeating-linear-gradient(180deg,#bd874a 0%,#deb477 2%,#d9a563 21%,#c69351 24%,#ac7236 25%); box-shadow: inset 0 2px #f1cf8d, 0 3px #714a27; }
  .hanging { margin-top: 24px; position: relative; }
  .hanging::before, .hanging::after { content:''; position:absolute; top:-19px; width:6px; height:18px; background: repeating-linear-gradient(#8d8981 0 4px,#443f38 4px 6px); }
  .hanging::before { left:15%; }
  .hanging::after { right:15%; }
  .feedback:empty { display:none; }
  @media(max-width:640px) { .proofs {grid-template-columns:minmax(0,1fr);} }
</style>
