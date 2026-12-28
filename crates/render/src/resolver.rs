//! The shared resolver: one place that owns every built asset and discovered
//! document for a compile, plus each asset's dependency
//! [ledger](twyla_core::ledger)
//! entries, which drive source-change revalidation and the dev server's watch
//! set.
//!
//! Every asset build gets its own [`DepRecorder`], owned here (not by the
//! build), so the files a build touched are known whether it succeeded or
//! failed. A failure is cached too ([`FailedAsset`]): it's re-reported as the
//! same error on every compile, without rebuilding, until one of its deps
//! changes — and its deps are watched, so fixing the broken file is noticed.
//! Build warnings are stored with the entry and re-emitted on every compile
//! that uses it, not just the one that built it.
//!
//! Before building a spec it hasn't seen, the resolver looks it up in the
//! on-disk [cache](crate::cache) ([`fetch`](Resolver::fetch)), and after a
//! successful build it writes an entry there; outputs go to the cache's
//! object store either way, so the resolver holds only paths. Failures are
//! cached in memory only.
//!
//! Assets and documents are deliberately *not* unified behind a trait. They
//! share a lot of bookkeeping — which lives here — but differ fundamentally:
//! an asset is content-addressed by its [`AssetSpec`], must be *built* (so it
//! persists across recompiles and is revalidated against its deps), and its output
//! path/URL is a derived naming layer. A document is "resolved" the moment it's
//! discovered (no build), keyed 1:1 by its `output`, and is cheap enough to
//! re-discover from scratch every compile — so it needs no caching or
//! revalidation at all. One struct, two maps, shared helpers — not a generic.
//!
//! `asset.js` is the one asset type built in *groups*: every `asset.js`
//! requested in a discovery pass with equal options is bundled together,
//! so modules they share become shared chunks. The group (its member set,
//! deps, and outcome) is the cached unit, in `js_groups`; the per-entry
//! records in `assets`/`failed` are derived from it every pass by
//! [`prebuild_js_groups`](Resolver::prebuild_js_groups). See there.

// `AssetSpec` keys `failed`; see the note atop `crate::asset`.
#![allow(clippy::mutable_key_type)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use comemo::Tracked;
use ecow::{EcoVec, eco_format, eco_vec};
use iddqd::IdHashMap;
use typst::World;
use typst::diag::{SourceDiagnostic, SourceResult};

use twyla_core::ledger::{self, Dep, DepRecorder, Revalidation};

use crate::asset::{
    AssetReq, AssetSpec, Built, Companion, CompanionKind, JsSpec, OutputReq, Resolution,
    ResolvedAsset, file, hash_spec, image, js, raw, sass, svg, typst_doc,
};
use crate::cache::{Cache, Loaded, SpecKey};
use crate::document::ResolvedDocument;
use crate::render::Emit;
use twyla_core::project::TwylaContext;
use typst::syntax::{FileId, Source, Span};
use typst_kit::packages::SystemPackages;

/// Owns every resolved asset and discovered document for a build.
///
/// The caller drives it: a one-shot build uses a fresh resolver; `serve` reuses
/// one across recompiles so the asset store persists (and
/// [`revalidate`](Self::revalidate) evicts what changed). Each *entry* is `Arc`-wrapped, so a fixed-point iteration
/// snapshots a whole map into a `TwylaIntrospector` (and the convergence
/// history) by cloning the table over shared `Arc`s — cheap — and mutating one
/// entry ([`Arc::make_mut`]) deep-copies just that entry, not the whole map.
pub struct Resolver {
    ctx: TwylaContext,
    /// Every asset built so far, keyed by its [`AssetSpec`]. Each carries its
    /// ledger [`deps`](ResolvedAsset::deps) and build warnings.
    assets: IdHashMap<Arc<ResolvedAsset>>,
    /// Every spec whose build failed, with what it touched. Disjoint from
    /// `assets`. Not visible to the introspector: a failed asset aborts the
    /// compile with its error.
    failed: HashMap<AssetSpec, FailedAsset>,
    /// Every `asset.js` group built, by group and member set (entry ids in
    /// path order). Persists across compiles like `assets`, revalidated
    /// against its deps, and pruned after every compile to the member sets
    /// that compile or the last successful one used
    /// ([`prune_js_groups`](Self::prune_js_groups)). More than one set per
    /// group may be cached: a compile can pass through intermediate member
    /// sets as its fixed-point passes discover (or drop) entries, and the
    /// next compile goes through them again.
    js_groups: HashMap<(JsGroupKey, Vec<FileId>), JsGroup>,
    /// Every document discovered so far, keyed by its `output` path.
    documents: IdHashMap<Arc<ResolvedDocument>>,
    /// The specs (by [`hash_spec`]) requested in the latest discovery pass,
    /// each with the output policies that pass asked for. Only these are
    /// emitted: an earlier pass of the same compile can request specs that
    /// the converged output no longer uses (e.g. a figure rendered before its
    /// cross-references resolved), or use a surviving spec differently (an
    /// `output:` path it later stops asking for), and those must not litter
    /// the output dir. Usage (`outputs`) isn't reset per pass instead,
    /// because it's part of the value convergence compares.
    pass_requested: HashMap<u128, Vec<OutputReq>>,
    /// Every `asset.js` request seen in regular pages in the current discovery
    /// pass.
    pass_js_reqs: Vec<AssetReq>,
    /// Feed-only `asset.js` requests carried from the previous pass of this
    /// compile so `prepare_pass` doesn't evict them before `build_feeds` runs
    /// on the next fixed-point iteration. Cleared in `reset_js_groups` and
    /// replaced after each pass's feed build.
    carry_feed_js_reqs: Vec<AssetReq>,
    /// Warnings of the assets requested since the last drain (e.g. a
    /// best-effort svg minify that fell back to verbatim), pushed on every
    /// request — fresh build or cache hit — so a cached asset's warnings
    /// aren't lost after the compile that built it. Drained into the sink by
    /// the compile loop after each discovery pass; the sink deduplicates.
    warnings: Vec<SourceDiagnostic>,
    /// The recorder of the asset build in progress (empty between builds). A
    /// field rather than a local in [`resolve_asset`](Self::resolve_asset)
    /// so that if a build *panics*, what it touched so far survives the
    /// unwind: [`asset_deps`](Self::asset_deps) includes it, and the dev
    /// server collects those before discarding the resolver.
    building: DepRecorder,
    /// The recorders of a parallel batch of builds in progress
    /// ([`prebuild_assets`](Self::prebuild_assets)), one per build; empty
    /// between batches. A field for the same reason as `building`.
    building_batch: Vec<DepRecorder>,
    /// Package sources for `asset.typst` sub-compiles, which read package
    /// files themselves (through `building`) rather than through the live
    /// world. See [`crate::render::system_packages`].
    packages: SystemPackages,
    /// Where every build's output goes as soon as it's built, so no output
    /// is held in memory (see [`crate::cache`]).
    cache: Cache,
    /// Counters for tests: how much work the asset pass did.
    pub stats: ResolverStats,
    /// Test hook: panic right after the next asset build, before its deps
    /// are filed, to exercise panic recovery.
    #[cfg(test)]
    #[doc(hidden)]
    pub inject_build_panic: bool,
}

/// A cached build failure. See the module docs.
#[derive(Debug, Clone)]
pub struct FailedAsset {
    /// The request span the diagnostics were built against (see [`respan`]).
    pub span: Span,
    /// Everything the failed build touched, up to the failure.
    pub deps: Vec<Dep>,
    pub warnings: Vec<SourceDiagnostic>,
    pub errors: EcoVec<SourceDiagnostic>,
    /// See [`ResolvedAsset::diag_sources`].
    pub diag_sources: Vec<Source>,
}

/// Which `asset.js` group a spec belongs to: entries with equal options
/// share a build, except without code splitting (`split: false`, `iife`),
/// where each entry is a group of its own (one file per entry).
///
/// Entries governed by different `tsconfig.json` files can't share a
/// rolldown build, but that isn't part of the key: finding an entry's
/// tsconfig reads the disk, so it happens inside the group's build (whose
/// deps record it), which runs one rolldown build per tsconfig.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct JsGroupKey {
    options: js::JsOptions,
    /// The entry, for a group of one.
    solo: Option<FileId>,
}

/// One member of an `asset.js` group in a pass: its path (the build
/// input), entry, and the span of (the first of) its requests.
type JsMember = (PathBuf, FileId, Span);

/// A cached `asset.js` group build.
struct JsGroup {
    /// Everything the build touched, up to a failure.
    deps: Vec<Dep>,
    /// Each member's [`Built`], in member order, or the group's errors.
    result: Result<Vec<Built>, Vec<String>>,
    warnings: Vec<String>,
    /// Whether the compile in progress (or the last one) used it.
    used: bool,
    /// Whether the last successful compile used it.
    kept: bool,
}

/// How much work the asset pass did over a resolver's lifetime. Lets tests
/// assert I/O budgets ("editing an unrelated page reads no asset sources")
/// without a filesystem shim.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResolverStats {
    /// Asset builds run (successful or not). An `asset.js` group build
    /// counts as one.
    pub builds: usize,
    /// rolldown builds run by `asset.js` group builds (normally one per
    /// group build).
    pub rolldown_builds: usize,
    /// Files whose contents were read: by builds, and by revalidation
    /// re-hashing a file whose stamp changed.
    pub content_reads: usize,
}

impl Resolver {
    /// A fresh, empty resolver. The stores fill as assets/documents are
    /// discovered and persist for the resolver's lifetime.
    pub fn new(ctx: &TwylaContext) -> Self {
        Self {
            ctx: ctx.clone(),
            assets: IdHashMap::new(),
            failed: HashMap::new(),
            js_groups: HashMap::new(),
            documents: IdHashMap::new(),
            pass_requested: HashMap::new(),
            pass_js_reqs: Vec::new(),
            carry_feed_js_reqs: Vec::new(),
            warnings: Vec::new(),
            building: DepRecorder::new(),
            building_batch: Vec::new(),
            packages: crate::render::system_packages(ctx),
            cache: Cache::with_template(&ctx.root, ctx.cache_dir.clone(), ctx.template.clone()),
            stats: ResolverStats::default(),
            #[cfg(test)]
            inject_build_panic: false,
        }
    }

    /// Drain the warnings asset builds queued since the last call.
    pub fn take_warnings(&mut self) -> Vec<SourceDiagnostic> {
        std::mem::take(&mut self.warnings)
    }

    /// The sources cached entries' diagnostics point into that their builds
    /// loaded themselves (see [`ResolvedAsset::diag_sources`]): what the
    /// compile's diagnostics are rendered against, ahead of the live world.
    pub fn diag_sources(&self) -> HashMap<FileId, Source> {
        self.assets
            .iter()
            .flat_map(|asset| asset.diag_sources.iter())
            .chain(self.failed.values().flat_map(|f| f.diag_sources.iter()))
            .map(|source| (source.id(), source.clone()))
            .collect()
    }

    // -- snapshots: cheap Arc clones for the introspector + convergence history -

    /// A cheap snapshot of the current asset set (refcount bump).
    pub fn assets_snapshot(&self) -> IdHashMap<Arc<ResolvedAsset>> {
        self.assets.clone()
    }

    /// A cheap snapshot of the current document set (refcount bump).
    pub fn documents_snapshot(&self) -> IdHashMap<Arc<ResolvedDocument>> {
        self.documents.clone()
    }

    // -- accessors for emission and listings --------------------------------

    /// Every currently-resolved asset, regardless of how it's used (see
    /// [`emittable_assets`](Self::emittable_assets) for the narrower set
    /// actually written).
    #[cfg(test)]
    pub fn resolved_assets(&self) -> impl Iterator<Item = &Arc<ResolvedAsset>> {
        self.assets.iter()
    }

    /// The ledger deps of every cached entry, built *or failed*: what the
    /// dev server must watch. Includes `.read()`-only assets (never emitted,
    /// but their sources still affect the inlined output) and failed builds
    /// (so fixing the file that broke them is noticed).
    pub fn asset_deps(&self) -> impl Iterator<Item = &Dep> {
        self.assets
            .iter()
            .flat_map(|asset| asset.deps.iter())
            .chain(self.failed.values().flat_map(|failed| failed.deps.iter()))
            .chain(self.js_groups.values().flat_map(|group| group.deps.iter()))
    }

    /// What the asset build in progress has touched so far. Empty unless a
    /// build panicked (see [`building`](Self::building)).
    pub fn interrupted_build_deps(&self) -> Vec<Dep> {
        let mut deps = self.building.deps();
        for rec in &self.building_batch {
            deps.extend(rec.deps());
        }
        deps
    }

    // -- compile lifecycle --------------------------------------------------

    /// Prepare the resolver for a new compile:
    /// 1. Revalidate cached assets (including `asset.js` groups and cached
    ///    failures) against disk so changed deps are evicted before anything
    ///    runs.
    /// 2. Clear per-compile asset usage so dropped `.url()`s stop emitting.
    /// 3. Reset per-compile `asset.js` group tracking and derived entry records.
    /// 4. Clear discovered documents so inline documents are collected fresh.
    pub fn begin_compile(&mut self) {
        self.revalidate();
        self.clear_asset_usage();
        self.reset_js_groups();
        self.reset_feeds();
        self.clear_documents();
    }

    /// Prepare the resolver for a discovery pass and prebuild its asset
    /// requests:
    /// 1. Forget documents collected in the previous pass and reset the
    ///    pass-local requested asset set (`pass_requested`).
    /// 2. Build/apply `asset.js` groups first, because grouping must see every
    ///    member of the pass before any entry is resolved.
    /// 3. Prebuild uncached assets eligible for parallel builds.
    pub fn prepare_pass<'r>(
        &mut self,
        world: Tracked<dyn World + '_>,
        reqs: impl IntoIterator<Item = &'r AssetReq>,
    ) {
        self.clear_documents();
        self.begin_pass();
        let reqs: Vec<&'r AssetReq> = reqs.into_iter().collect();
        self.pass_js_reqs = reqs
            .iter()
            .filter(|req| matches!(req.spec, AssetSpec::Js(_)))
            .map(|req| (*req).clone())
            .collect();
        let all_js: Vec<AssetReq> = self
            .pass_js_reqs
            .iter()
            .chain(self.carry_feed_js_reqs.iter())
            .cloned()
            .collect();
        self.prebuild_js_groups(all_js.iter());
        self.prebuild_assets(world, reqs);
    }

    /// Finalize resolver state after a compile finishes (whether it
    /// `succeeded` or failed):
    /// 1. Prune cached `asset.js` groups to those used by this compile or the
    ///    last successful one (always, so repeated failed compiles stay bounded).
    /// 2. On success, sweep stale unstable on-disk cache entries and collect
    ///    unreferenced cache objects.
    pub fn finish_compile(&mut self, succeeded: bool) {
        self.prune_js_groups(succeeded);
        if succeeded {
            self.tidy_cache();
        }
    }

    /// Build eligible specs among `reqs` in parallel if they are still
    /// unresolved and have no cached failure, and file the outcomes as
    /// [`resolve_asset`](Self::resolve_asset) would. The per-request
    /// bookkeeping (usage, warnings, errors) is still `resolve_asset`'s, which
    /// then finds each spec already stored.
    ///
    /// Builds are independent — each reads through its own [`DepRecorder`]
    /// and only reads `&self` — so a pass's batch of new assets (e.g. many
    /// `asset.typst` figures) runs across all cores instead of one by one.
    /// `asset.js` specs are skipped: they're built in groups by
    /// [`prebuild_js_groups`](Self::prebuild_js_groups).
    fn prebuild_assets<'r>(
        &mut self,
        world: Tracked<dyn World + '_>,
        reqs: impl IntoIterator<Item = &'r AssetReq>,
    ) {
        use rayon::prelude::*;
        let mut seen = HashSet::new();
        let todo: Vec<&AssetReq> = reqs
            .into_iter()
            .filter(|req| {
                // Resolve project examples on the calling thread. Their nested
                // JS builds wait for Rolldown, which needs free Rayon workers.
                !matches!(
                    req.spec,
                    AssetSpec::Js(_) | AssetSpec::Feed(_) | AssetSpec::ProjectExample(_)
                ) && !self.assets.contains_key(&req.spec)
                    && !self.failed.contains_key(&req.spec)
                    && seen.insert(&req.spec)
            })
            .collect();
        // A batch of one gains nothing; `resolve_asset` builds it.
        if todo.len() < 2 {
            return;
        }
        self.building_batch = todo.iter().map(|_| DepRecorder::new()).collect();
        let this = &*self;
        let results: Vec<Fetched> = todo
            .par_iter()
            .zip(this.building_batch.par_iter())
            .map(|(req, rec)| this.fetch(world, &req.spec, req.span, rec))
            .collect();
        let recorders = std::mem::take(&mut self.building_batch);
        for ((req, rec), fetched) in todo.into_iter().zip(recorders).zip(results) {
            self.file(req, fetched, &rec);
        }
    }

    /// `spec`'s asset, from the on-disk cache if an entry there still holds,
    /// else built. Every file a build reads goes through `rec`; a cache hit
    /// reads through nothing (its deps come from the entry).
    fn fetch(
        &self,
        world: Tracked<dyn World + '_>,
        spec: &AssetSpec,
        span: Span,
        rec: &DepRecorder,
    ) -> Fetched {
        let key = self.cache.spec_key(spec);
        if let Some(loaded) = self.cache.load(&key) {
            return Fetched::Loaded(loaded);
        }
        let mut warnings = Vec::new();
        let mut diag_sources = Vec::new();
        let result = self.build_asset(world, spec, span, rec, &mut warnings, &mut diag_sources);
        Fetched::Built {
            key,
            result,
            warnings,
            diag_sources,
        }
    }

    /// Store what [`fetch`](Self::fetch) got for `req` in `assets` (or
    /// `failed`), with the deps `rec` recorded, and write a fresh build to
    /// the on-disk cache.
    fn file(&mut self, req: &AssetReq, fetched: Fetched, rec: &DepRecorder) {
        match fetched {
            Fetched::Loaded(loaded) => {
                self.stats.content_reads += loaded.content_reads;
                let mut asset = resolved_asset(&self.ctx, req.spec.clone(), req.span, loaded.built);
                asset.deps = loaded.deps;
                // The warnings' spans are gone; say which asset they're from.
                asset.warnings = loaded
                    .warnings
                    .iter()
                    .map(|warning| {
                        SourceDiagnostic::warning(
                            req.span,
                            eco_format!(
                                "{} had a warning the last time it was built: {warning}",
                                req.spec.describe()
                            ),
                        )
                    })
                    .collect();
                self.assets.insert_overwrite(Arc::new(asset));
            }
            Fetched::Built {
                key,
                result,
                warnings,
                diag_sources,
            } => {
                self.stats.builds += 1;
                self.stats.content_reads += rec.content_reads();
                let deps = rec.take();
                match result {
                    Ok(mut asset) => {
                        asset.deps = deps;
                        asset.warnings = warnings;
                        asset.diag_sources = diag_sources;
                        self.cache
                            .save(&key, &asset.built, &asset.deps, &asset.warnings);
                        self.assets.insert_overwrite(Arc::new(asset));
                    }
                    Err(errors) => {
                        self.failed.insert(
                            req.spec.clone(),
                            FailedAsset {
                                span: req.span,
                                deps,
                                warnings,
                                errors,
                                diag_sources,
                            },
                        );
                    }
                }
            }
        }
    }

    /// The assets actually written as files: one item per distinct resolved
    /// non-read output path. An asset only ever `.read()` (inlined into the HTML,
    /// never linked or explicitly emitted) is omitted — nothing references the
    /// file, so writing it would just litter the output dir.
    pub fn emittable_assets(&self) -> impl Iterator<Item = (String, Arc<ResolvedAsset>)> + '_ {
        self.requested_assets().flat_map(|(asset, policies)| {
            let mut paths = Vec::<String>::new();
            for resolution in &asset.resolutions {
                if matches!(resolution.policy, OutputReq::Read)
                    || !policies.contains(&resolution.policy)
                {
                    continue;
                }
                if !paths.contains(&resolution.output_path) {
                    paths.push(resolution.output_path.clone());
                }
            }
            paths.into_iter().map(|path| (path, Arc::clone(asset)))
        })
    }

    /// The [`File`](CompanionKind::File) and [`Worker`](CompanionKind::Worker)
    /// companions of the assets only ever
    /// `.read()` (which [`emittable_assets`](Self::emittable_assets) omits):
    /// an inlined `asset.js` entry still references its `?url` files and
    /// `?worker`s by their absolute URLs, so they're emitted on their own.
    pub fn read_only_file_companions(&self) -> Vec<Companion> {
        let mut out = Vec::new();
        for (asset, policies) in self.requested_assets() {
            let read_only =
                !policies.is_empty() && policies.iter().all(|p| matches!(p, OutputReq::Read));
            if !read_only {
                continue;
            }
            for companion in &asset.built.companions {
                if matches!(companion.kind, CompanionKind::File | CompanionKind::Worker) {
                    out.push(companion.clone());
                }
            }
        }
        out
    }

    /// Every collected document, in deterministic (`output`-keyed) order (for
    /// the `documents()` listing and final harvest).
    pub fn documents(&self) -> impl Iterator<Item = &ResolvedDocument> {
        self.documents.iter().map(|stored| &**stored)
    }

    /// Forget every discovered document. Called at the start of each compile
    /// and discovery pass: unlike assets (expensive to build, cached across
    /// recompiles), documents are cheap to re-discover and their source `.typ`
    /// files are already typst dependencies, so there's no reason to persist
    /// them — each compile rediscovers the full set fresh.
    fn clear_documents(&mut self) {
        self.documents = IdHashMap::new();
    }

    /// The resolved assets the latest discovery pass requested, with the
    /// output policies it requested them under.
    fn requested_assets(&self) -> impl Iterator<Item = (&Arc<ResolvedAsset>, &[OutputReq])> {
        self.assets.iter().filter_map(|asset| {
            let policies = self.pass_requested.get(&hash_spec(&asset.spec))?;
            Some((asset, policies.as_slice()))
        })
    }

    /// Start a discovery pass: forget which specs the previous pass
    /// requested (see `pass_requested`).
    fn begin_pass(&mut self) {
        self.pass_requested.clear();
        self.pass_js_reqs.clear();
    }

    /// Forget how assets were used (clears each asset's `outputs`). Called once
    /// at the start of each compile: assets themselves persist across recompiles,
    /// but their usage is rebuilt from scratch as this compile re-discovers
    /// requests, so a call site that dropped its `.url()` stops emitting the file.
    fn clear_asset_usage(&mut self) {
        if self.assets.is_empty() {
            return;
        }
        for mut asset in self.assets.iter_mut() {
            let asset = Arc::make_mut(&mut *asset);
            asset.outputs.clear();
            asset.output_spans.clear();
            asset.resolutions.clear();
        }
    }

    /// Start a compile's `asset.js` grouping: forget the per-entry records
    /// derived from the last compile's groups (every pass derives them
    /// afresh, see [`prebuild_js_groups`](Self::prebuild_js_groups)), and
    /// mark every cached group unused.
    fn reset_js_groups(&mut self) {
        self.assets
            .retain(|asset| !matches!(asset.spec, AssetSpec::Js(_)));
        self.failed
            .retain(|spec, _| !matches!(spec, AssetSpec::Js(_)));
        self.carry_feed_js_reqs.clear();
        for group in self.js_groups.values_mut() {
            group.used = false;
        }
    }

    /// Drop cached `asset.feed` results at the start of each compile: feeds
    /// depend on live site documents and templates, so `compile_bundle_loop`
    /// rebuilds them fresh each compile.
    fn reset_feeds(&mut self) {
        self.assets
            .retain(|asset| !matches!(asset.spec, AssetSpec::Feed(_)));
        self.failed
            .retain(|spec, _| !matches!(spec, AssetSpec::Feed(_)));
    }

    /// Drop `asset.feed` records that are no longer requested in the current
    /// discovery pass (e.g. a preliminary pass's empty feed spec).
    pub fn retain_live_feeds(&mut self, live: &HashSet<AssetSpec>) {
        self.assets
            .retain(|asset| !matches!(asset.spec, AssetSpec::Feed(_)) || live.contains(&asset.spec));
        self.failed
            .retain(|spec, _| !matches!(spec, AssetSpec::Feed(_)) || live.contains(spec));
        if live.is_empty() {
            self.carry_feed_js_reqs.clear();
        }
    }

    /// File a feed asset built by `compile_bundle_loop` into `assets` (or
    /// `failed`), ready for [`resolve_asset`](Self::resolve_asset) to record
    /// its per-request output policies and return any error.
    pub fn file_feed_result(
        &mut self,
        spec: AssetSpec,
        span: Span,
        result: SourceResult<Built>,
        warnings: Vec<SourceDiagnostic>,
    ) {
        match result {
            Ok(built) => {
                self.failed.remove(&spec);
                let mut asset = resolved_asset(&self.ctx, spec, span, built);
                asset.warnings = warnings;
                if let Some(old) = self.assets.get(&asset.spec) {
                    if old.built == asset.built && old.warnings == asset.warnings {
                        return;
                    }
                    asset.outputs = old.outputs.clone();
                    asset.output_spans = old.output_spans.clone();
                    asset.resolutions = old.resolutions.clone();
                }
                self.assets.insert_overwrite(Arc::new(asset));
            }
            Err(errors) => {
                self.assets.remove(&spec);
                self.failed.insert(
                    spec,
                    FailedAsset {
                        span,
                        deps: Vec::new(),
                        warnings,
                        errors,
                        diag_sources: Vec::new(),
                    },
                );
            }
        }
    }

    /// Look up a resolved asset by its spec.
    pub fn resolved_asset_by_spec(&self, spec: &AssetSpec) -> Option<&Arc<ResolvedAsset>> {
        self.assets.get(spec)
    }

    /// Prebuild and resolve extra non-feed assets discovered while rendering
    /// feed entry HTML (without clearing `pass_requested` or `documents`).
    pub fn resolve_extra_assets(
        &mut self,
        world: Tracked<dyn World + '_>,
        reqs: &[AssetReq],
    ) -> SourceResult<()> {
        let non_feed: Vec<&AssetReq> = reqs
            .iter()
            .filter(|req| !matches!(req.spec, AssetSpec::Feed(_)))
            .collect();
        let next_feed_js: Vec<AssetReq> = non_feed
            .iter()
            .filter(|req| matches!(req.spec, AssetSpec::Js(_)))
            .map(|req| (*req).clone())
            .collect();
        if next_feed_js != self.carry_feed_js_reqs {
            self.carry_feed_js_reqs = next_feed_js;
            let all_js: Vec<AssetReq> = self
                .pass_js_reqs
                .iter()
                .chain(self.carry_feed_js_reqs.iter())
                .cloned()
                .collect();
            self.prebuild_js_groups(all_js.iter());
        }
        if non_feed.is_empty() {
            return Ok(());
        }
        self.prebuild_assets(world, non_feed.iter().copied());
        let mut errors = EcoVec::new();
        for req in non_feed {
            if let Err(errs) = self.resolve_asset(world, req) {
                errors.extend(errs);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// How many `asset.js` group builds are cached (for tests).
    #[cfg(test)]
    #[doc(hidden)]
    pub fn js_group_count(&self) -> usize {
        self.js_groups.len()
    }

    /// Every object an asset (or `asset.js` group build) in memory has as
    /// its output or a companion: what the on-disk cache must not delete.
    fn live_objects(&self) -> HashSet<[u8; 32]> {
        let groups = self
            .js_groups
            .values()
            .flat_map(|g| g.result.iter().flatten());
        let mut live = HashSet::new();
        for built in self.assets.iter().map(|a| &a.built).chain(groups) {
            let companions = built.companions.iter().map(|c| (&c.emit, c.sha256));
            for (emit, sha) in std::iter::once((&built.emit, built.sha256)).chain(companions) {
                if matches!(emit, Emit::Object(_)) {
                    live.insert(sha);
                }
            }
        }
        live
    }

    /// Tidy the on-disk cache: delete this run's entries for unstable specs
    /// it no longer holds ([`Cache::sweep_unstable`]), then the objects
    /// nothing refers to ([`Cache::collect`]). Called after every successful
    /// compile.
    fn tidy_cache(&self) {
        let keep = self
            .assets
            .iter()
            .filter(|asset| !asset.spec.is_stable())
            .map(|asset| self.cache.spec_key(&asset.spec).hex)
            .collect();
        self.cache.sweep_unstable(&keep);
        self.cache.collect(&self.live_objects());
    }

    /// Drop every cached `asset.js` group that neither this compile nor the
    /// last successful one used. Called at the end of every compile,
    /// `succeeded` or not, so the cache stays bounded however many failed
    /// attempts serve makes in a row. A failed compile may not have reached
    /// every group, so it also keeps the last successful compile's (ready
    /// for when the error is fixed; their deps stay watched).
    fn prune_js_groups(&mut self, succeeded: bool) {
        for group in self.js_groups.values_mut() {
            if succeeded {
                group.kept = group.used;
            }
        }
        self.js_groups.retain(|_, group| group.used || group.kept);
    }

    // -- discovery: build/collect on demand, deduping by key ----------------

    /// Build every `asset.js` group among `reqs`. Called with every request
    /// of a discovery pass, before any is [resolved](Self::resolve_asset):
    /// it is what files every `asset.js` spec's record in `assets` (or
    /// `failed`), which `resolve_asset` only reads.
    ///
    /// A group's members are exactly the `asset.js` requests of this pass
    /// with its key: discovery replays every live request each pass (see
    /// `discover_requests`), so an entry no longer requested drops out, and
    /// its record with it. Each group is built for its member set (or taken
    /// from the cache), sorted by path, so the output depends only on the
    /// set, never on discovery order. A changed member set changes the
    /// members' values (shared chunks, hashes), which the fixed-point loop
    /// iterates on until the sets — and so the values — stop changing.
    ///
    /// A failed group fails every member, each blamed at its own request.
    /// The group's warnings are queued once per pass, at the first member
    /// (they're about shared modules, not one entry).
    fn prebuild_js_groups<'a>(&mut self, reqs: impl IntoIterator<Item = &'a AssetReq>) {
        // This pass's members, by group. Keyed by (path, id): the path gives
        // the build order, and the id keeps distinct entries distinct.
        type Members = BTreeMap<(PathBuf, u16), (FileId, Span)>;
        let mut groups: HashMap<JsGroupKey, Members> = HashMap::new();
        let mut failed_entries: Vec<(AssetSpec, Span, String, Vec<Dep>)> = Vec::new();
        let roots = self.ctx.file_roots();
        for req in reqs {
            let AssetSpec::Js(JsSpec { entry, options }) = &req.spec else {
                continue;
            };
            let rec = DepRecorder::new();
            let path = match roots.resolve_tracked(*entry, &rec) {
                Ok(path) => path,
                Err(err) => {
                    failed_entries.push((
                        req.spec.clone(),
                        req.span,
                        format!("asset.js: {err}"),
                        rec.take(),
                    ));
                    continue;
                }
            };
            let key = JsGroupKey {
                options: options.clone(),
                solo: (!options.split).then_some(*entry),
            };
            groups
                .entry(key)
                .or_default()
                .entry((path, entry.into_raw().get()))
                .or_insert((*entry, req.span));
        }

        // Records of entries no longer requested go.
        let live: HashSet<AssetSpec> = groups
            .iter()
            .flat_map(|(key, members)| {
                members.values().map(|(entry, _)| {
                    AssetSpec::Js(JsSpec {
                        entry: *entry,
                        options: key.options.clone(),
                    })
                })
            })
            .chain(failed_entries.iter().map(|(spec, ..)| spec.clone()))
            .collect();
        self.assets
            .retain(|asset| !matches!(asset.spec, AssetSpec::Js(_)) || live.contains(&asset.spec));
        self.failed
            .retain(|spec, _| !matches!(spec, AssetSpec::Js(_)) || live.contains(spec));

        for (spec, span, msg, deps) in failed_entries {
            self.assets.remove(&spec);
            self.failed.insert(
                spec,
                FailedAsset {
                    span,
                    deps,
                    warnings: Vec::new(),
                    errors: eco_vec![SourceDiagnostic::error(span, msg)],
                    diag_sources: Vec::new(),
                },
            );
        }

        // In a fixed order, so warnings are queued deterministically.
        let mut groups: Vec<(JsGroupKey, Vec<JsMember>)> = groups
            .into_iter()
            .map(|(key, members)| {
                let members = members
                    .into_iter()
                    .map(|((path, _), (id, span))| (path, id, span))
                    .collect();
                (key, members)
            })
            .collect();
        groups.sort_by(|(_, a), (_, b)| {
            let paths = |m: &Vec<JsMember>| -> Vec<PathBuf> {
                m.iter().map(|(path, _, _)| path.clone()).collect()
            };
            paths(a).cmp(&paths(b))
        });
        for (key, members) in groups {
            self.apply_js_group(key, &members);
        }
    }

    /// Build (or find in the cache) `key`'s group for `members`, and
    /// (re)write every member's record from it.
    fn apply_js_group(&mut self, key: JsGroupKey, members: &[JsMember]) {
        let cache_key = (
            key,
            members.iter().map(|(_, id, _)| *id).collect::<Vec<_>>(),
        );

        if !self.js_groups.contains_key(&cache_key) {
            let paths: Vec<PathBuf> = members.iter().map(|(path, _, _)| path.clone()).collect();

            let mut group =
                js::build_group(&self.ctx, &paths, &cache_key.0.options, &self.building);
            if let Ok(built) = &mut group.result {
                built.iter_mut().for_each(|built| self.cache.absorb(built));
            }
            #[cfg(test)]
            if std::mem::take(&mut self.inject_build_panic) {
                panic!("injected asset build panic");
            }
            self.stats.builds += 1;
            self.stats.rolldown_builds += group.rolldown_builds;
            self.stats.content_reads += self.building.content_reads();
            let deps = self.building.take();
            self.js_groups.insert(
                cache_key.clone(),
                JsGroup {
                    deps,
                    result: group.result,
                    warnings: group.warnings,
                    used: false,
                    kept: false,
                },
            );
        }
        let group = self.js_groups.get_mut(&cache_key).expect("just built");
        group.used = true;

        let message = |m: &String| eco_format!("asset.js: {m}");
        let first_span = members[0].2;
        self.warnings.extend(
            group
                .warnings
                .iter()
                .map(|w| SourceDiagnostic::warning(first_span, message(w))),
        );
        for (i, (_, entry, span)) in members.iter().enumerate() {
            let spec = AssetSpec::Js(JsSpec {
                entry: *entry,
                options: cache_key.0.options.clone(),
            });
            match &group.result {
                Ok(built) => {
                    self.failed.remove(&spec);
                    let mut asset = resolved_asset(&self.ctx, spec, *span, built[i].clone());
                    if let Some(old) = self.assets.get(&asset.spec) {
                        if old.built == asset.built {
                            continue;
                        }
                        // Keep the usage this compile's requests recorded
                        // so far.
                        asset.outputs = old.outputs.clone();
                        asset.output_spans = old.output_spans.clone();
                        asset.resolutions = old.resolutions.clone();
                    }
                    self.assets.insert_overwrite(Arc::new(asset));
                }
                Err(errors) => {
                    self.assets.remove(&spec);
                    let error = |e| SourceDiagnostic::error(*span, message(e));
                    self.failed.insert(
                        spec,
                        FailedAsset {
                            span: *span,
                            // The group's, in `js_groups`.
                            deps: Vec::new(),
                            // Queued with the group's, above.
                            warnings: Vec::new(),
                            errors: errors.iter().map(error).collect(),
                            diag_sources: Vec::new(),
                        },
                    );
                }
            }
        }
    }

    /// Ensure `req`'s spec is built and stored, and record how this request uses
    /// it. The build is a no-op if the spec is already resolved (so repeated
    /// requests across iterations or call sites build once); the usage
    /// ([`outputs`](ResolvedAsset::outputs)) is unioned every time, so an asset
    /// both `.url()` and `.read()` ends up carrying both.
    ///
    /// A spec whose build failed is not rebuilt: its cached errors are
    /// returned again (until [`revalidate`](Self::revalidate) sees one of its
    /// deps change).
    pub fn resolve_asset(
        &mut self,
        world: Tracked<dyn World + '_>,
        req: &AssetReq,
    ) -> SourceResult<()> {
        let policies = self.pass_requested.entry(hash_spec(&req.spec)).or_default();
        for output in &req.outputs {
            if !policies.contains(output) {
                policies.push(output.clone());
            }
        }
        if !self.assets.contains_key(&req.spec) && !self.failed.contains_key(&req.spec) {
            // `asset.js` specs are built by `prebuild_js_groups` and
            // `asset.feed` specs by `compile_bundle_loop`, never here.
            if matches!(req.spec, AssetSpec::Js(_)) {
                return Err(eco_vec![SourceDiagnostic::error(
                    req.span,
                    "asset.js: internal error: this entry was not built with its group",
                )]);
            }
            if matches!(req.spec, AssetSpec::Feed(_)) {
                return Err(eco_vec![SourceDiagnostic::error(
                    req.span,
                    "asset.feed: internal error: this feed was not built by the compile loop",
                )]);
            }
            // The recorder belongs to the resolver, not the build: whatever
            // the build touched before failing (or panicking) is kept.
            let fetched = self.fetch(world, &req.spec, req.span, &self.building);
            #[cfg(test)]
            if std::mem::take(&mut self.inject_build_panic) {
                panic!("injected asset build panic");
            }
            let rec = std::mem::take(&mut self.building);
            self.file(req, fetched, &rec);
        }
        if let Some(failed) = self.failed.get(&req.spec) {
            let (from, to) = (failed.span, req.span);
            self.warnings
                .extend(failed.warnings.iter().map(|w| respan(w, from, to)));
            return Err(failed.errors.iter().map(|e| respan(e, from, to)).collect());
        }
        let mut asset = self.assets.get_mut(&req.spec).expect("just resolved");
        let asset = Arc::make_mut(&mut *asset);
        let (from, to) = (asset.span, req.span);
        self.warnings
            .extend(asset.warnings.iter().map(|w| respan(w, from, to)));
        for output in &req.outputs {
            if !asset.outputs.contains(output) {
                asset.outputs.push(output.clone());
                asset.output_spans.push((output.clone(), req.span));
            }
        }
        Ok(())
    }

    /// Resolve per-usage output policies into concrete bundle paths and URLs.
    pub fn resolve_outputs(
        &mut self,
        mut eval_derive: impl FnMut(
            &typst::foundations::Func,
            &ResolvedAsset,
            Span,
        ) -> SourceResult<String>,
    ) -> SourceResult<()> {
        let ctx = self.ctx.clone();
        for mut stored in self.assets.iter_mut() {
            let asset = Arc::make_mut(&mut *stored);
            let default_path = ctx.default_asset_output(&asset.built);

            let mut explicit = Vec::<(OutputReq, String)>::new();
            for policy in &asset.outputs {
                // Blame the request that asked for this policy this compile.
                let span = asset
                    .output_spans
                    .iter()
                    .find(|(p, _)| p == policy)
                    .map_or(asset.span, |(_, span)| *span);
                let path = match policy {
                    OutputReq::Fixed(raw) => Some(
                        ctx.resolve_asset_output(raw.as_str())
                            .map_err(|err| eco_vec![SourceDiagnostic::error(span, err)])?,
                    ),
                    OutputReq::Derive(func) => {
                        let raw = eval_derive(func, asset, span)?;
                        Some(
                            ctx.resolve_asset_output(&raw)
                                .map_err(|err| eco_vec![SourceDiagnostic::error(span, err)])?,
                        )
                    }
                    OutputReq::Read | OutputReq::Auto => None,
                };
                if let Some(path) = path {
                    explicit.push((policy.clone(), path));
                }
            }

            let mut distinct_explicit = Vec::<String>::new();
            for (_, path) in &explicit {
                if !distinct_explicit.contains(path) {
                    distinct_explicit.push(path.clone());
                }
            }
            let auto_path = match distinct_explicit.as_slice() {
                [path] => path.clone(),
                _ => default_path,
            };

            let mut resolutions = Vec::new();
            for policy in &asset.outputs {
                let path = explicit
                    .iter()
                    .find(|(p, _)| p == policy)
                    .map(|(_, path)| path.clone())
                    .unwrap_or_else(|| auto_path.clone());
                let url = ctx.asset_url(&path);
                resolutions.push(Resolution {
                    policy: policy.clone(),
                    output_path: path,
                    url,
                });
            }
            resolutions.sort_by(|a, b| {
                a.output_path
                    .cmp(&b.output_path)
                    .then_with(|| format!("{:?}", a.policy).cmp(&format!("{:?}", b.policy)))
            });
            asset.output_path = auto_path.clone();
            asset.url = ctx.asset_url(&auto_path);
            asset.resolutions = resolutions;
        }
        Ok(())
    }

    /// Collect a discovered document, keyed by `output`. The *same* document
    /// reaching this twice — shown inline and `.url()`'d, or `.url()`'d
    /// repeatedly — dedups silently to one. Two *different* documents claiming
    /// one `output` is a conflict and errors.
    pub fn collect_document(&mut self, doc: &ResolvedDocument) -> SourceResult<()> {
        if let Some(existing) = self.documents.get(doc.output.as_str()) {
            if **existing != *doc {
                return Err(eco_vec![
                    SourceDiagnostic::error(
                        doc.body.span(),
                        format!("two different documents target the output `{}`", doc.output),
                    )
                    .with_hint("each `document(..)` needs a distinct `output:`")
                ]);
            }
            return Ok(());
        }
        self.documents.insert_overwrite(Arc::new(doc.clone()));
        Ok(())
    }

    /// Process one spec into a [`ResolvedAsset`]: dispatch to the per-type build,
    /// file its output in the object store, then add the shared fingerprinted
    /// output path + URL.
    /// Every file read goes through `rec`; warnings go to `warnings` (stored
    /// with the entry by the caller).
    fn build_asset(
        &self,
        world: Tracked<dyn World + '_>,
        spec: &AssetSpec,
        span: Span,
        rec: &DepRecorder,
        warnings: &mut Vec<SourceDiagnostic>,
        diag_sources: &mut Vec<Source>,
    ) -> SourceResult<ResolvedAsset> {
        let _scope = typst_timing::TimingScope::with_span(spec.kind(), Some(span.into_raw()));
        let roots = self.ctx.file_roots();
        let mut built = match spec {
            AssetSpec::File(spec) => file::build(spec, roots, span, rec)?,
            AssetSpec::Sass(spec) => sass::build(spec, roots, span, rec)?,
            // `Raw` is in-memory bytes — it can't fail, so it needs no span.
            AssetSpec::Raw(spec) => raw::build(spec),
            AssetSpec::Svg(spec) => svg::build(spec, roots, span, rec, warnings)?,
            AssetSpec::Image(spec) => image::build(world, spec, roots, &self.packages, span, rec)?,
            AssetSpec::Typst(spec) => typst_doc::build(
                world,
                spec,
                roots,
                &self.packages,
                span,
                rec,
                warnings,
                diag_sources,
            )?,
            AssetSpec::Js(_) => unreachable!("built in groups by `prebuild_js_groups`"),
            AssetSpec::Feed(_) => unreachable!("built by `compile_bundle_loop`"),
            AssetSpec::ProjectExample(spec) => {
                crate::examples::build_project_example(&self.ctx, spec, span, rec)?
            }
            AssetSpec::DirTree(spec) => {
                crate::examples::build_dir_tree(&self.ctx, spec, span, rec)?
            }
        };
        self.cache.absorb(&mut built);
        Ok(resolved_asset(&self.ctx, spec.clone(), span, built))
    }

    // -- invalidation -------------------------------------------------------

    /// Check every cached entry (built or failed) against the disk with
    /// [`ledger::revalidate`]: evict the ones whose deps changed, and refresh
    /// the stamps of ones whose deps were only touched. A no-op on the first
    /// compile (empty store); called at the top of each compile so what
    /// survives seeds the next one. Documents aren't revalidated — they're
    /// cleared and re-discovered each compile
    /// ([`clear_documents`](Self::clear_documents)).
    fn revalidate(&mut self) {
        let mut reads = 0;
        // An evicted `asset.js` group takes no per-entry records with it:
        // those are rederived every compile (see `reset_js_groups`).
        self.js_groups.retain(
            |_, group| match ledger::revalidate(&group.deps, &mut reads) {
                Revalidation::Valid => true,
                Revalidation::Restamped(deps) => {
                    group.deps = deps;
                    true
                }
                Revalidation::Changed => false,
            },
        );
        self.failed.retain(
            |_, failed| match ledger::revalidate(&failed.deps, &mut reads) {
                Revalidation::Valid => true,
                Revalidation::Restamped(deps) => {
                    failed.deps = deps;
                    true
                }
                Revalidation::Changed => false,
            },
        );
        self.assets.retain(
            |mut asset| match ledger::revalidate(&asset.deps, &mut reads) {
                Revalidation::Valid => true,
                Revalidation::Restamped(deps) => {
                    Arc::make_mut(&mut *asset).deps = deps;
                    true
                }
                Revalidation::Changed => false,
            },
        );
        self.stats.content_reads += reads;
    }
}

/// What [`Resolver::fetch`] got for a spec. Short-lived (filed right
/// away), so its variants' size difference doesn't matter.
#[allow(clippy::large_enum_variant)]
enum Fetched {
    /// A still-valid entry of the on-disk cache.
    Loaded(Loaded),
    /// A fresh build (`result`), with what it reported on the side.
    Built {
        key: SpecKey,
        result: SourceResult<ResolvedAsset>,
        warnings: Vec<SourceDiagnostic>,
        diag_sources: Vec<Source>,
    },
}

/// A [`Built`] as a [`ResolvedAsset`]: adds the default output path and URL.
/// Usage, deps and warnings are left empty for the caller to fill in.
fn resolved_asset(ctx: &TwylaContext, spec: AssetSpec, span: Span, built: Built) -> ResolvedAsset {
    let output_path = ctx.default_asset_output(&built);
    let url = ctx.asset_url(&output_path);
    let preload = built.preload.iter().map(|p| ctx.asset_url(p)).collect();
    ResolvedAsset {
        spec,
        span,
        built,
        output_path,
        url,
        resolutions: Vec::new(),
        preload,
        // Filled in by `resolve_asset` from the request(s) that reached it.
        outputs: Vec::new(),
        output_spans: Vec::new(),
        // Filled in by the caller from the recorder it owns.
        deps: Vec::new(),
        warnings: Vec::new(),
        diag_sources: Vec::new(),
    }
}

/// A cached diagnostic, re-pointed at the current request. Diagnostics blame
/// the span of the request that ran the build; spans in an edited file are
/// renumbered, so replaying the old one could point at the wrong code (or
/// nowhere). Spans elsewhere (e.g. inside an `asset.typst` document) are left
/// alone — if that file changed, the entry was evicted anyway.
fn respan(diag: &SourceDiagnostic, from: Span, to: Span) -> SourceDiagnostic {
    let mut diag = diag.clone();
    if diag.span == from.into() {
        diag.span = to.into();
    }
    diag
}
