<script lang="ts">
  import { Check, Folder, FolderOpen } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { errorDetail, shownPath, type LanguagePair } from './ipc';
  import { chatgptProvider, isLocalProvider } from './providers';
  import type { WorkbenchState } from './state.svelte';
  import { isEdited, maxUnits, worldChanges, worldReviewRows, worldText, type WorldProposal, type WorldReviewRow, type WorldScan } from './worldCopy';
  import Window from './Window.svelte';
  import WorldPreview from './WorldPreview.svelte';
  import { fontIssues, fontLookup, indexSurfaces, loadFonts } from './worldPreview';

  let { wb, close }: { wb: WorkbenchState; close: () => void } = $props();
  const id = $props.id();
  type Operation = 'scan' | 'translate' | 'copy';
  let resourcePack = $state(true);
  let force = $state(false);
  let external = $state(false);
  let dedup = $state<'global' | 'context' | 'none'>('context');
  let scan = $state.raw<WorldScan | null>(null);
  let review = $state.raw<{ pair: LanguagePair; model: string | null; proposal: WorldProposal | null } | null>(null);
  let rows = $state<WorldReviewRow[]>([]);
  let busy = $state<Operation | null>(null);
  let problem = $state<string | null>(null);
  let output = $state<string | null>(null);
  let page = $state(0);
  let packOnly = $derived(scan?.pack != null && !scan.pack.options.force);
  let pair = $derived(scan?.pack ? { source: scan.pack.options.source, target: scan.pack.options.target } : wb.pair);
  const pageSize = 20;
  let t = $derived(worldText(wb.locale));
  let model = $derived(wb.settings?.translate_model ?? '');
  // Free or plan-covered runs say so; a paid model's numbers come with its native prompt.
  let cost = $derived.by(() => {
    const provider = model.split('/', 1)[0] ?? '';
    return isLocalProvider(provider) ? wb.text.localCost : provider === chatgptProvider ? wb.text.planQuota : null;
  });
  let modelExtraction = $derived(scan?.pack?.options.force && review?.proposal != null);
  let changes = $derived(scan && review && worldChanges(scan, review.proposal, rows));
  let pages = $derived(Math.ceil(rows.length / pageSize));
  let shown = $derived(rows.slice(page * pageSize, (page + 1) * pageSize));
  let unsupported = $derived(scan?.unsupported.reduce((sum, chunk) => sum + chunk.count, 0) ?? 0);
  let errorTitle = $derived(errorLabel(problem));
  let active = $state<string | null>(null);
  let occurrence = $state(0);
  let fonts = $state.raw<string[]>([]);
  let loaded = $state.raw<Awaited<ReturnType<typeof loadFonts>>>();
  let sourceLookup = $derived(fontLookup(scan?.preview?.fonts, loaded));
  let lookup = $derived(fontLookup(scan?.preview?.fonts, loaded, fonts,
    (scan?.data_version ?? 0) < 3463 ? 'minecraft:uniform' : 'minecraft:default'));
  let surfaces = $derived(indexSurfaces(scan?.preview));
  let byId = $derived(new Map(rows.map((row) => [row.field.id, row])));
  let warnings = $derived.by(() => {
    const found = new Map<string, string[]>();
    if (!loaded) return found;
    for (const [key, uses] of surfaces) {
      const row = byId.get(key);
      if (!row || !isEdited(row)) continue;
      const fonts = fontIssues(row, uses, lookup);
      if (fonts.length) found.set(key, fonts);
    }
    return found;
  });

  $effect(() => {
    const data = scan?.preview;
    const controller = new AbortController();
    loaded = undefined;
    if (data) void loadFonts(data, controller.signal).then((ready) => {
      if (ready && !controller.signal.aborted) loaded = ready;
    });
    return () => controller.abort();
  });

  function toggleFont(id: string) {
    if (!busy) fonts = fonts.includes(id) ? fonts.filter((f) => f !== id) : [...fonts, id];
  }

  function showPreview(key: string) {
    const fonts = warnings.get(key);
    const uses = surfaces.get(key) ?? [];
    occurrence = Math.max(0, uses.findIndex((s) => s.runs.some((r) => r.key === key && r.font && fonts?.includes(r.font))));
    active = key;
  }

  async function nextWarning() {
    const keys = Array.from(warnings.keys());
    const key = keys[(keys.indexOf(active ?? '') + 1) % keys.length];
    if (!key) return;
    const index = rows.findIndex((row) => row.field.id === key);
    page = Math.floor(index / pageSize);
    showPreview(key);
    await tick();
    document.getElementById(id + '-draft-' + index)?.focus();
  }

  function errorLabel(raw: string | null) {
    if (!raw) return wb.text.error;
    const code = raw.split(':', 1)[0] ?? '';
    if (code === 'world-pair') return wb.text.invalidPair;
    return Object.hasOwn(t, code) ? t[code as keyof typeof t] : wb.text.error;
  }

  async function perform(operation: Operation, action: () => Promise<void>) {
    if (busy) return;
    busy = operation;
    problem = null;
    try { await action(); }
    catch (error) {
      const detail = errorDetail(error);
      if (detail !== 'Cancelled by the user.') problem = detail;
    } finally { busy = null; }
  }

  async function focusHeading(part: 'world' | 'review' | 'output') {
    await tick();
    document.getElementById(`${id}-${part}`)?.focus();
  }

  function resetScan() {
    scan = null;
    fonts = [];
    review = null;
    rows = [];
    active = null;
    page = 0;
    output = null;
    problem = null;
  }

  function chooseWorld() {
    return perform('scan', async () => {
      const pack = resourcePack ? { ...wb.pair, force, external, dedup } : undefined;
      const picked = await wb.client.call('world_scan', { pack });
      if (!picked) return;
      resetScan();
      scan = picked;
      void focusHeading('world');
    });
  }

  function openReview(world: WorldScan, pair: LanguagePair, model: string | null, proposal: WorldProposal | null) {
    rows = worldReviewRows(world, proposal);
    active = null;
    review = { pair, model, proposal };
    page = 0;
    output = null;
    void focusHeading('review');
  }

  function manualReview() {
    if (scan && !busy) openReview(scan, pair, null, null);
  }

  function translate() {
    const world = scan;
    if (!world?.fields.length || !model || !wb.validPair) return;
    const chosenPair = pair;
    const chosenModel = model;
    return perform('translate', async () => {
      const proposal = await wb.client.call('world_translate', { digest: world.digest, ...chosenPair, model: chosenModel });
      openReview(world, chosenPair, chosenModel, proposal);
    });
  }

  function selectPage() {
    for (const row of shown) if (isEdited(row)) row.checked = true;
  }

  function writeCopy() {
    const world = scan;
    const selected = changes;
    if (!world || !selected) return;
    return perform('copy', async () => {
      const destination = await wb.client.call('world_copy', { digest: world.digest, changes: selected, fonts });
      if (destination) {
        output = destination;
        void focusHeading('output');
      }
    });
  }
</script>

<Window title={wb.text.world} closeLabel={wb.text.close} {close} locked={busy !== null} width={920}>
  <div class="world stack">
    <section class="world-summary stack" aria-label={t.choose}>
      <div class="actions">
        <label class="inline-check"><input type="checkbox" bind:checked={resourcePack} disabled={busy !== null} onchange={resetScan} />{t.pack}</label>
        {#if resourcePack}
          <label class="inline-check"><input type="checkbox" bind:checked={force} disabled={busy !== null} onchange={resetScan} />Force Extraction</label>
          <label class="inline-check"><input type="checkbox" bind:checked={external} disabled={busy !== null} onchange={resetScan} />{t.externalPack}</label>
          <span class="mono factline">{pair.source} → {pair.target}</span>
        {/if}
      </div>
      {#if resourcePack}
        {#if force}
          <label class="actions">{t.dedup}
            <select class="control" bind:value={dedup} disabled={busy !== null} onchange={resetScan}>
              <option value="context">{t.context} (context)</option>
              <option value="global">{t.global} (global)</option>
              <option value="none">{t.none} (none)</option>
            </select>
          </label>
        {/if}
        <p class="detail-text">{force ? t.extract : t.packOnly} {external ? t.chooseZip : ''}</p>
        {#if !wb.validPair}<p class="danger-text">{wb.text.invalidPair}</p>{/if}
      {/if}
      <div class="actions justify-between">
        <h3 id={`${id}-world`} tabindex="-1" class="world-name"><Folder size={18} strokeWidth={1.5} aria-hidden="true" />{scan ? shownPath(scan.world) : wb.text.noFolder}</h3>
        <button class={['control', { primary: !scan }]} type="button" disabled={busy !== null || (resourcePack && !wb.validPair)} onclick={chooseWorld}>{t.choose}</button>
      </div>
      {#if scan}
        <p class="factline">{wb.number(scan.regions)} {t.regions} · {wb.number(scan.chunks)} {t.chunks} · {wb.number(scan.fields.length)} {wb.text.strings}</p>
        {#if scan.empty_entities.length}
          <details class="detail-text">
            <summary class="warning-text">{t.emptyRegions} · {wb.number(scan.empty_entities.length)}</summary>
            {#each scan.empty_entities as path}<div class="location mono">{path}</div>{/each}
          </details>
        {/if}
        {#if scan.pack}
          <p class="factline mono">{scan.pack.input ?? '∅'} → {packOnly ? 'resources.zip' : scan.pack.destination}{#if scan.pack.options.force && scan.pack.fallback} · fallback{/if}</p>
          <p class="factline">{t.references} · {wb.number(Object.values(scan.pack.references).reduce((sum, n) => sum + n, 0))} · {t.extracted} · {wb.number(scan.pack.extracted)}</p>
          {#if scan.pack.missing.length}
            <details class="detail-text">
              <summary class="warning-text">{t.missing} · {wb.number(scan.pack.missing.length)}</summary>
              {#each scan.pack.missing as key}<div class="location mono">{key}</div>{/each}
            </details>
          {/if}
        {/if}
        {#if unsupported}
          <details class="detail-text">
            <summary class="warning-text">{wb.number(unsupported)} · {t.unsupported}</summary>
            <ul>
              {#each scan.unsupported as chunk (`${chunk.compression}:${chunk.external}`)}
                <li>{chunk.external ? t.external : t.compression} <code>{chunk.compression}</code> · {wb.number(chunk.count)}</li>
              {/each}
            </ul>
          </details>
        {/if}
        {#if !scan.fields.length}<p class="subtle" role="status">{t.empty}</p>{/if}
      {:else}
        <p class="detail-text">{t.closed}</p>
        <p class="factline">{t.scope}{#if resourcePack} · {t.commands}{/if}</p>
      {/if}
    </section>
    <p class="detail-text">{resourcePack ? t.packLocal : t.local}</p>

    {#if busy}
      <p class="factline" role="status">{busy === 'scan' ? t.scan : busy === 'translate' ? t.translating : packOnly ? t.savingPack : t.copying}</p>
    {/if}
    {#if problem}
      <div class="issue stack" role="alert">
        <p class="danger-text">{errorTitle}</p>
        <details class="detail-text"><summary>{wb.text.raw}</summary><pre class="raw-error mono">{problem}</pre></details>
      </div>
    {/if}

    {#if scan?.fields.length && !review}
      <section class="world-actions stack" aria-label={t.translate}>
        <div class="actions">
          <span class="mono" title={wb.text.sourceLocale}>{pair.source}</span><span aria-hidden="true">→</span>
          <span class="mono" title={wb.text.targetLocale}>{pair.target}</span>
          <span class="subtle">·</span><span class="mono" title={wb.text.translateModel}>{model || wb.text.noModel}</span>
          {#if cost}<span class="subtle">·</span><span>{cost}</span>{/if}
        </div>
        {#if !wb.validPair}<p class="danger-text">{wb.text.invalidPair}</p>{/if}
        <p class="detail-text">{scan?.pack ? t.packPrivacy : t.privacy}</p>
        <div class="actions justify-end">
          <button class="control primary" type="button" disabled={busy !== null} onclick={manualReview}>{t.manual}</button>
          <button class="control" type="button" disabled={busy !== null || !model || !wb.validPair} onclick={translate}>{t.translate}</button>
        </div>
      </section>
    {/if}

    {#if review && !output}
      <section class="inspection stack" aria-label={wb.text.review} aria-busy={busy !== null}>
        <div class="actions justify-between">
          <h3 id={`${id}-review`} tabindex="-1" class="font-semibold">{wb.text.review} <span class="count">{wb.number(rows.length)}</span></h3>
          <span class="factline mono">{review.pair.source} → {review.pair.target}{#if review.model} · {review.model}{/if}</span>
        </div>
        {#if review.proposal && !review.proposal.changes.length}
          <p class="warning-text" role="status">{t.noProposals}</p>
          {#if !rows.some(isEdited)}
            <div class="stack">
              <p class="detail-text">{scan?.pack ? t.packPrivacy : t.privacy}</p>
              <div class="actions">
                <button class="control" type="button" disabled={busy !== null || !model || !wb.validPair} onclick={translate}>{wb.text.retranslate}</button>
                {#if cost}<span class="factline">{cost}</span>{/if}
              </div>
            </div>
          {/if}
        {/if}
        {#if review.proposal?.provider_error}
          <details class="detail-text" role="status">
            <summary class="warning-text">{t.providerError}</summary>
            <pre class="raw-error mono">{review.proposal.provider_error}</pre>
          </details>
        {/if}
        <div class="actions justify-between">
          <p class="factline">{modelExtraction && review.proposal?.changes.length ? t.modelReview : scan?.pack ? t.packReview : t.review}</p>
          <button class="control quiet" type="button" disabled={busy !== null || !shown.some(isEdited)} onclick={selectPage}>{wb.text.selectShown}</button>
        </div>
        {#if scan?.preview?.truncated}<p class="warning-text">{t.partialPreview}</p>{/if}
        {#if warnings.size}
          <div class="actions justify-between issue">
            <span class="warning-text" role="status">{t.fontAlert} · {wb.number(warnings.size)}</span>
            <button type="button" class="control" disabled={busy !== null} onclick={nextWarning}>{t.nextAlert}</button>
          </div>
        {/if}
        <div class="world-table">
          <div class="compare-head" aria-hidden="true"><span>{wb.text.source} · {review.pair.source}</span><span>{wb.text.target} · {review.pair.target}</span></div>
          {#each shown as row, i (row.field.id)}
            {@const uses = surfaces.get(row.field.id)}
            {@const alert = warnings.get(row.field.id)}
            {@const kind = t[row.field.kind]}
            <article class={['world-row', { selected: row.checked && isEdited(row) }]}>
              <div class="row-heading">
                <label class="inline-check">
                  <input type="checkbox" aria-label={`${wb.text.selected} · ${kind} · ${row.field.id}`}
                    bind:checked={row.checked} disabled={busy !== null || !isEdited(row)} />
                  <strong>{kind}{#if row.field.part !== null} · {wb.number(row.field.part)}{/if}</strong>
                </label>
                <code class="mono location">{row.field.id}</code>
                {#if scan?.pack}
                  <span class="factline">{t.references} · {wb.number(Object.hasOwn(scan.pack.references, row.field.id) ? scan.pack.references[row.field.id]! : 0)}</span>
                {/if}
                {#if uses}
                  <button class="control quiet" type="button" aria-expanded={active === row.field.id}
                    onclick={() => active === row.field.id ? active = null : showPreview(row.field.id)}>
                    {alert ? t.fontAlert : t.preview}{#if uses.length > 1} · {uses.length}{/if}
                  </button>
                {/if}
              </div>
              {#if scan?.pack && Object.hasOwn(scan.pack.contexts, row.field.id)}
                {#each scan.pack.contexts[row.field.id] ?? [] as hint}
                  <p class="factline location mono">{hint}</p>
                {/each}
              {/if}
              <div class="comparison">
                <p class="source" lang={review.pair.source.replaceAll('_', '-')} dir="auto"><span class="sr-only">{wb.text.source}: </span>{row.field.source}</p>
                <div class="stack">
                  <label class="field-label">
                    <span class="sr-only">{wb.text.target} · {kind} · {row.field.id}</span>
                    <textarea class="field" id={id + '-draft-' + (page * pageSize + i)} maxlength={maxUnits[row.field.kind]} rows={row.field.kind === 'book_page' || row.field.kind === 'display_text' ? 4 : 2}
                      disabled={busy !== null} bind:value={row.value} oninput={() => { if (!modelExtraction) row.checked = false; }} lang={review.pair.target.replaceAll('_', '-')} dir="auto"></textarea>
                  </label>
                  {#if alert}
                    <button class="control quiet warning-text location" type="button" onclick={() => showPreview(row.field.id)}>{t.fontAlert} · {alert.join(' · ')}</button>
                  {/if}
                  {#if review.proposal && !row.hasSuggestion}<p class="factline">{t.noProposal}</p>{/if}
                </div>
              </div>
              {#if uses && active === row.field.id}
                <WorldPreview surfaces={uses} rows={byId} version={scan?.data_version ?? 0} active={row.field.id} {lookup} {t} initial={occurrence}
                  {sourceLookup} {fonts} {toggleFont} locked={busy !== null} client={scan?.preview?.client}
                  editable={scan?.pack ? scan.preview?.editable_fonts ?? [] : []}
                  sourceLabel={wb.text.source} targetLabel={wb.text.target} previous={wb.text.previous} next={wb.text.next} />
              {/if}
            </article>
          {/each}
        </div>
        {#if pages > 1}
          <nav class="actions justify-end" aria-label={wb.text.review}>
            <button class="control" type="button" disabled={busy !== null || page === 0} onclick={() => (page -= 1)}>{wb.text.previous}</button>
            <span class="factline" role="status">{wb.number(page + 1)} / {wb.number(pages)}</span>
            <button class="control" type="button" disabled={busy !== null || page + 1 === pages} onclick={() => (page += 1)}>{wb.text.next}</button>
          </nav>
        {/if}
      </section>
      <div class="actions justify-end copy-bar">
        {#if fonts.length}
          <span class="factline">{t.fontChanges} · {fonts.join(' · ')}</span>
        {/if}
        <span class="factline" role="status">{wb.text.selected} · {wb.number(changes?.length ?? 0)}</span>
        <button class="control primary" type="button" disabled={busy !== null || !changes} onclick={writeCopy}>
          <FolderOpen size={16} strokeWidth={1.5} />{changes?.length === 0 ? t.sourceOnly : packOnly ? t.savePack : t.destination}
        </button>
      </div>
    {/if}

    {#if output}
      <section class="result stack" role="status">
        <h3 id={`${id}-output`} tabindex="-1" class="actions font-semibold ok-text"><Check size={16} />{packOnly ? t.savedPack : t.done}</h3>
        <code class="location mono">{shownPath(output)}</code>
      </section>
    {/if}
  </div>
</Window>

<style>
  .world, .world-table, .comparison > * { min-width: 0; }
  .world :is(button, input, textarea, summary, [tabindex='-1']):focus-visible { outline: 2px solid var(--cream); outline-offset: 1px; }
  .world-summary { padding-bottom: 12px; border-bottom: 1px solid var(--line); }
  .world-name { display: flex; gap: 8px; align-items: center; font-size: var(--text-md); font-weight: 650; overflow-wrap: anywhere; }
  .world-name :global(svg) { flex: none; color: var(--cream); }
  .world-actions { padding-block: 12px; border-top: 1px solid var(--line-soft); }
  .issue, .result { padding: 12px; border-inline-start: 2px solid var(--danger); background: var(--danger-soft); }
  .result { border-color: var(--ok); background: var(--sage-soft); }
  .count { color: var(--fg-muted); margin-inline-start: 4px; font-variant-numeric: tabular-nums; }
  .inspection { gap: 8px; }
  .compare-head, .comparison { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; padding-inline: 12px; }
  .compare-head { padding-block: 8px; font-size: var(--text-xs); color: var(--fg-muted); background: var(--bg-deep); }
  .world-row { padding-block: 8px 12px; border-bottom: 1px solid var(--line-soft); }
  .world-row.selected { background: color-mix(in srgb, var(--cream) 8%, var(--surface)); box-shadow: inset 2px 0 var(--cream); }
  .row-heading { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 12px; padding: 0 12px 8px; }
  .inline-check { display: inline-flex; gap: 8px; align-items: center; }
  .inline-check input { accent-color: var(--cream); }
  .row-heading code { color: var(--fg-muted); font-size: var(--text-xs); }
  .location { overflow-wrap: anywhere; }
  .source { white-space: pre-wrap; overflow-wrap: anywhere; color: var(--fg-2); line-height: var(--leading-body); }
  .comparison textarea { resize: vertical; width: 100%; font-size: var(--text-sm); line-height: var(--leading-body); }
  .copy-bar { position: sticky; bottom: 0; padding: 8px 0; border-top: 1px solid var(--line); background: var(--surface); }
</style>
