//! Twyla's version typst's `compile` / `compile_impl` fixed-point loop,
//! plus twyla's per-document metadata harvest.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, OnceLock};

use comemo::{Track, Tracked, TrackedMut};
use ecow::{EcoString, EcoVec, eco_format, eco_vec};
use iddqd::IdHashMap;
use indicatif::MultiProgress;
use typst::World;
use typst::diag::{HintedString, Severity, SourceDiagnostic, SourceResult, StrResult, Warned};
use typst::foundations::{
    Arg, Args, BundlePath, ClosureParamInfo, Content, Context, Dynamic, IntoValue, Label, Module,
    NativeElement, Output, ParamInfo, Selector, SequenceElem, Smart, Str, StyleChain, StyledElem,
    Styles, Target, TargetElem, Value,
};
use typst::syntax::{FileId, Span, Spanned, VirtualPath};
use typst_bundle::Bundle;
use typst_library::engine::{Engine, Route, Sink, Traced};
use typst_library::introspection::{
    DocumentPosition, EmptyIntrospector, Introspection, Introspector, Location, Locator, MAX_ITERS,
    analyze,
};
use typst_library::model::{DocumentElem, DocumentInfo, Numbering};
use typst_library::routines::{Arenas, RealizationKind};
use typst_utils::Protected;

use twyla_core::project::{TwylaContext, present_output};

use crate::asset::{AssetReqIntrospect, Companion, ResolvedAsset, hash_spec};
use crate::document::{
    DOCUMENTS_LIST_KEY, DeclSpan, DocumentAtIntrospect, DocumentBodyAtIntrospect,
    DocumentBodyIntrospect, DocumentOutput, DocumentsArrayIntrospect, ResolvedDocument,
    ResolvedDocumentIntrospect, TwylaCurrentDocument, TwylaDocument, derive_output,
    document_body_key, document_meta_key,
};
use crate::progress;
use crate::redirect::{Redirect, RedirectStatus};
use crate::resolver::Resolver;

/// The product of one bundle compile, consumed by [`crate::render`] to assemble
/// the output map. `pages` is every page's twyla `document` metadata — a
/// [`ResolvedDocument`] whether it came from a `content/*.typ` file or an inline
/// `document(..)`, same shape, two discovery paths — and `assets` is every
/// emittable asset. Both are plain lists `render` iterates once (it keys its own
/// output map); the element types let it move each entry into an `Output` with
/// no clone.
pub struct CompiledBundle {
    pub bundle: Bundle,
    pub pages: Vec<ResolvedDocument>,
    pub assets: Vec<(String, Arc<ResolvedAsset>)>,
    /// Companions to emit on their own: see
    /// [`Resolver::read_only_file_companions`].
    pub companions: Vec<Companion>,
    /// Number of layout iterations the fixed-point loop ran.
    #[cfg(test)]
    pub iterations: usize,
}

/// Compile `pages` into a [`Bundle`] *and* harvest each page's twyla
/// `document` metadata. Each source is evaluated exactly once; that single
/// eval feeds both the harvest, `template(body, ..)` wrapping, and relayout
/// loop.
pub fn compile_bundle(
    ctx: &TwylaContext,
    world: &dyn World,
    template: &Module,
    sources: &[FileId],
    resolver: &mut Resolver,
    progress: &MultiProgress,
) -> Warned<SourceResult<CompiledBundle>> {
    let mut sink = Sink::new();
    let traced = Traced::default();
    let output = compile_bundle_impl(
        ctx,
        world.track(),
        template,
        traced.track(),
        &mut sink,
        sources,
        resolver,
        progress,
    )
    .map_err(deduplicate);
    resolver.finish_compile(output.is_ok());
    Warned {
        output,
        warnings: sink.warnings(),
    }
}

/// A harvested file page together with its template-wrapped body.
struct WrappedFile {
    doc: ResolvedDocument,
    wrapped: Content,
}

#[allow(clippy::too_many_arguments)]
fn compile_bundle_impl(
    ctx: &TwylaContext,
    world: Tracked<dyn World + '_>,
    template: &Module,
    traced: Tracked<Traced>,
    sink: &mut Sink,
    sources: &[FileId],
    resolver: &mut Resolver,
    progress: &MultiProgress,
) -> SourceResult<CompiledBundle> {
    // Revalidate cached assets against disk, reset per-compile usage/grouping
    // state, and drop the previous compile's discovered documents.
    resolver.begin_compile();

    let library = world.library();
    let empty = EmptyIntrospector;
    let mut engine = Engine {
        library,
        world,
        introspector: Protected::new(empty.track()),
        traced,
        sink: sink.track_mut(),
        route: Route::default(),
    };

    // Evaluate each file once, harvest its (documents-independent) `#set
    // document` metadata, and apply the active template's `template(body, ..)`
    // outer wrapper. Eval and file wrapping are fixed for the whole compile —
    // the relayout loop below only re-*realizes*. Inline / `#context`
    // `document(..)` calls inside these bodies are discovered later, via the
    // sink, during that render — not here (so they ride the same pass as asset
    // resolution).
    let bar = progress::phase(progress, "eval", Some(sources.len()));
    let evaled = engine.parallelize(sources, |engine, id| -> SourceResult<WrappedFile> {
        let body = eval_file(engine, *id)?;
        let (doc, has_extra) = harvest_metadata(ctx, engine, *id, body)?;
        // The wrapper sees final metadata. The original body starts with
        // filename defaults, then its own set rules take effect in order.
        let mut initial = Styles::new();
        initial.set(TwylaDocument::title, None);
        initial.set(TwylaDocument::date, None);
        initial.set(TwylaDocument::description, None);
        initial.set(
            TwylaDocument::kind,
            Smart::Custom(ctx.default_kind(id.vpath().get_with_slash()).into()),
        );
        initial.set(TwylaDocument::extra, Value::Dict(Default::default()));
        initial.set(TwylaDocument::draft, false);
        initial.set(TwylaDocument::redirect, None);
        initial.set(TwylaDocument::redirect_status, RedirectStatus(302));
        // Omitted extra stays None in `documents()`, while both the Typst
        // `document.extra` field and the `extra:` template argument default to
        // an empty dictionary. Explicit `extra: none` survives.
        let page_extra = if has_extra {
            doc.extra.clone()
        } else {
            Value::Dict(Default::default())
        };
        let wrapped = apply_template(
            ctx,
            engine,
            template,
            &doc,
            page_extra.clone(),
            doc.body.clone().styled_with_map(initial),
        )?;
        bar.inc(1);
        let mut styles = metadata_styles(&doc);
        if !has_extra {
            styles.set(TwylaDocument::extra, page_extra);
        }
        Ok(WrappedFile {
            doc,
            wrapped: wrapped.styled_with_map(styles),
        })
    });
    let mut files: Vec<WrappedFile> = Vec::new();
    for res in evaled {
        files.push(res?);
    }
    drop(bar);

    // One fixed point: typst introspection, asset resolution, and document
    // discovery all converge together (see [`compile_bundle_loop`]).
    let (bundle, iterations) = compile_bundle_loop(
        ctx, world, template, traced, sink, &files, resolver, progress,
    )?;
    #[cfg(not(test))]
    let _ = iterations;

    // Every page (file pages first, then discovered inline documents — both
    // already `ResolvedDocument`s) and every emittable asset, as the flat lists
    // render iterates.
    let mut pages: Vec<ResolvedDocument> = files.into_iter().map(|f| f.doc).collect();
    pages.extend(resolver.documents().cloned());
    let assets: Vec<(String, Arc<ResolvedAsset>)> = resolver.emittable_assets().collect();
    let companions = resolver.read_only_file_companions();
    Ok(CompiledBundle {
        bundle,
        pages,
        assets,
        companions,
        #[cfg(test)]
        iterations,
    })
}

/// Apply the `template(body, ..)` export from `template` as an outer wrapper
/// around `body`, passing resolved document properties as named arguments.
///
/// - Missing export: leave `body` unchanged.
/// - Exported non-function: compilation error pointing at the binding.
/// - Exported function: if it declares an argument sink (`..` / `..args`), pass
///   every document property; otherwise pass only the named parameters the
///   function explicitly declares (so templates without `..` stay forwards-
///   compatible as new properties are added).
fn apply_template(
    ctx: &TwylaContext,
    engine: &mut Engine,
    template: &Module,
    doc: &ResolvedDocument,
    extra: Value,
    body: Content,
) -> SourceResult<Content> {
    let Some(binding) = template.scope().get("template") else {
        return Ok(body);
    };
    let span = binding.span();
    let func = match binding.read() {
        Value::Func(func) => func.clone(),
        other => {
            return Err(eco_vec![
                SourceDiagnostic::error(
                    span,
                    eco_format!(
                        "expected `template` in template to be a function, found {}",
                        other.ty()
                    ),
                )
                .with_hint(eco_format!(
                    "while wrapping page `/{}` (kind `{}`)",
                    doc.output,
                    doc.kind
                ))
            ]);
        }
    };
    let call_span = if !span.is_detached() {
        span
    } else {
        doc.span.0
    };
    let has_sink = func.params().any(|p| {
        matches!(
            p,
            ParamInfo::Closure(info) if matches!(info.v, ClosureParamInfo::Sink { .. })
        )
    });
    let accepted: HashSet<EcoString> = if has_sink {
        HashSet::new()
    } else {
        func.params()
            .filter_map(|p| match p {
                ParamInfo::Closure(info) => match &info.v {
                    ClosureParamInfo::Named { name, .. } => Some(name.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    };

    let mut args = Args::new(call_span, [body]);
    let mut push_named = |name: &'static str, value: Value| {
        if has_sink || accepted.contains(name) {
            args.items.push(Arg {
                span: call_span,
                name: Some(Str::from(name)),
                value: Spanned::new(value, call_span),
            });
        }
    };
    push_named("url", ctx.document_url(&doc.output).into_value());
    push_named("output", present_output(&doc.output).into_value());
    push_named("source", doc.source_path().into_value());
    push_named("title", doc.title.clone().into_value());
    push_named("date", doc.date.into_value());
    push_named("description", doc.description.clone().into_value());
    push_named("kind", doc.kind.clone().into_value());
    push_named("draft", doc.draft.into_value());
    push_named("extra", extra);
    push_named("redirect", doc.redirect.clone().into_value());
    push_named("redirect-status", doc.redirect_status.into_value());

    let value = func.call(engine, Context::none().track(), args)?;
    value
        .cast::<Content>()
        .map_err(|err| hinted_error(call_span, err))
}

/// Evaluate a single content file into its body content. Mirrors the eval
/// step of `typst::compile_impl`, but per-file (no virtual main / include).
fn eval_file(engine: &mut Engine, id: FileId) -> SourceResult<Content> {
    let source = engine.world.source(id).map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            Span::detached(),
            ecow::EcoString::from(err)
        )]
    })?;
    Ok(typst_eval::eval(
        engine.world,
        engine.library,
        engine.traced,
        TrackedMut::reborrow_mut(&mut engine.sink),
        Route::default().track(),
        &source,
    )?
    .content())
}

/// The introspector twyla feeds into each realization pass.
///
/// It is an ordinary bundle introspector (the previous iteration's output, or
/// empty on the first pass) *plus* twyla's resolved assets and document
/// listing, surfaced through the open-ended [`Introspector::value`] hook. So
/// `asset.*().url()`/`.read()`, inline `document(..).url()`, and `documents()`
/// all read back through that one tracked hook — their resolution rides the
/// same comemo introspection convergence as counters and queries, with no
/// style-chain channels.
///
/// Every method except [`value`](Self::value) delegates to `inner`; the
/// snapshots are cheap [`Arc`] clones of the resolver's stores (see
/// [`Resolver::assets_snapshot`]), so building one per iteration — and keeping
/// the per-iteration history for [`analyze`] — is nearly free.
pub struct TwylaIntrospector {
    inner: Arc<dyn Introspector>,
    assets: IdHashMap<Arc<ResolvedAsset>>,
    /// The file-page rows of the `documents()` listing, as ready-made dicts.
    /// Constant across the whole compile (derived from the eval'd files), so
    /// shared by `Arc`.
    file_docs: Arc<Vec<Value>>,
    /// Per-document metadata dicts for file pages, keyed by
    /// `document_meta_key(&doc.output)` for O(1) `value()` lookups and
    /// per-document comemo invalidation. Constant across the whole compile.
    file_meta: Arc<HashMap<u128, Value>>,
    /// Raw evaluated bodies of file pages, keyed by `document_body_key(&doc.output)`.
    /// Constant across the whole compile, so shared by `Arc`.
    file_bodies: Arc<HashMap<u128, Content>>,
    /// The discovered inline-page rows of the `documents()` listing, in
    /// `documents.iter()` order, built once per iteration.
    inline_docs: Vec<Value>,
    /// Per-document metadata dicts for discovered inline pages, keyed by
    /// `document_meta_key(&doc.output)` for O(1) `value()` lookups.
    inline_meta: HashMap<u128, Value>,
    /// Raw evaluated bodies of discovered inline pages, keyed by
    /// `document_body_key(&doc.output)` for O(1) `value()` lookups.
    inline_bodies: HashMap<u128, Content>,
    /// Cached `DOCUMENTS_LIST_KEY` array (`file_docs` + `inline_docs`), built
    /// lazily at most once per pass so repeated `documents()` calls share it.
    documents_list: OnceLock<Value>,
}

impl TwylaIntrospector {
    fn new(
        inner: Arc<dyn Introspector>,
        assets: IdHashMap<Arc<ResolvedAsset>>,
        documents: &IdHashMap<Arc<ResolvedDocument>>,
        file_docs: Arc<Vec<Value>>,
        file_meta: Arc<HashMap<u128, Value>>,
        file_bodies: Arc<HashMap<u128, Content>>,
        ctx: &TwylaContext,
    ) -> Self {
        let mut inline_docs = Vec::with_capacity(documents.len());
        let mut inline_meta = HashMap::with_capacity(documents.len());
        let mut inline_bodies = HashMap::with_capacity(documents.len());
        for doc in documents {
            let dict = doc.to_dict(ctx).into_value();
            inline_meta.insert(document_meta_key(&doc.output), dict.clone());
            inline_bodies.insert(document_body_key(&doc.output), doc.body.clone());
            inline_docs.push(dict);
        }
        Self {
            inner,
            assets,
            file_docs,
            file_meta,
            file_bodies,
            inline_docs,
            inline_meta,
            inline_bodies,
            documents_list: OnceLock::new(),
        }
    }

    /// The `documents()` listing: the constant file-page rows followed by every
    /// inline document discovered so far. Built lazily at most once per pass
    /// and cached in `documents_list` so repeated `documents()` calls share the
    /// resulting `Value::Array`.
    fn documents_value(&self) -> Value {
        self.documents_list
            .get_or_init(|| {
                let mut docs = Vec::with_capacity(self.file_docs.len() + self.inline_docs.len());
                docs.extend(self.file_docs.iter().cloned());
                docs.extend(self.inline_docs.iter().cloned());
                Value::Array(docs.into_iter().collect())
            })
            .clone()
    }
}

impl Introspector for TwylaIntrospector {
    fn query(&self, selector: &Selector) -> EcoVec<Content> {
        self.inner.query(selector)
    }

    fn query_first(&self, selector: &Selector) -> Option<Content> {
        self.inner.query_first(selector)
    }

    fn query_unique(&self, selector: &Selector) -> StrResult<Content> {
        self.inner.query_unique(selector)
    }

    fn query_label(&self, label: Label) -> StrResult<&Content> {
        self.inner.query_label(label)
    }

    fn query_labelled(&self) -> EcoVec<Content> {
        self.inner.query_labelled()
    }

    fn query_count_before(&self, selector: &Selector, end: Location) -> usize {
        self.inner.query_count_before(selector, end)
    }

    fn label_count(&self, label: Label) -> usize {
        self.inner.label_count(label)
    }

    fn locator(&self, key: u128, base: Location) -> Option<Location> {
        self.inner.locator(key, base)
    }

    fn pages(&self, location: Location) -> Option<NonZeroUsize> {
        self.inner.pages(location)
    }

    fn page(&self, location: Location) -> Option<NonZeroUsize> {
        self.inner.page(location)
    }

    fn position(&self, location: Location) -> Option<DocumentPosition> {
        self.inner.position(location)
    }

    fn page_numbering(&self, location: Location) -> Option<&Numbering> {
        self.inner.page_numbering(location)
    }

    fn page_supplement(&self, location: Location) -> Option<&Content> {
        self.inner.page_supplement(location)
    }

    fn anchor(&self, location: Location) -> Option<&EcoString> {
        self.inner.anchor(location)
    }

    fn document(&self, location: Location) -> Option<Location> {
        self.inner.document(location)
    }

    fn path(&self, location: Location) -> Option<&VirtualPath> {
        self.inner.path(location)
    }

    /// Twyla's extension: answer the documents-listing key with the cached
    /// `documents()` array, per-document metadata keys with each page's dict,
    /// per-document body keys with each page's raw evaluated `Content`, and any
    /// asset-spec-hash key with the resolved asset (as a `Value::Dyn`, downcast
    /// back by [`AssetReqIntrospect`]). Everything else falls through to the
    /// bundle introspector.
    fn value(&self, key: u128) -> Option<Value> {
        if key == DOCUMENTS_LIST_KEY {
            return Some(self.documents_value());
        }
        if let Some(meta) = self.file_meta.get(&key) {
            return Some(meta.clone());
        }
        if let Some(meta) = self.inline_meta.get(&key) {
            return Some(meta.clone());
        }
        if let Some(body) = self.file_bodies.get(&key) {
            return Some(Value::Content(body.clone()));
        }
        if let Some(body) = self.inline_bodies.get(&key) {
            return Some(Value::Content(body.clone()));
        }
        // Keyed by `hash_spec(spec)`, not the spec itself, so this is a scan
        // rather than a map lookup — the asset set is small.
        self.assets
            .iter()
            .find(|asset| hash_spec(&asset.spec) == key)
            .map(|asset| Value::Dyn(Dynamic::from_arc(asset.clone())))
            .or_else(|| self.inner.value(key))
    }
}

/// The single fixed-point loop: typst's introspection convergence, asset URL
/// resolution, and document discovery all settle here together. Mirrors the
/// loop in `typst::compile_impl`, but each iteration rebuilds the bundle content
/// from the file pages *plus every document discovered so far*, feeds in a
/// [`TwylaIntrospector`] that answers asset/document reads, then resolves
/// whatever that realization requested.
///
/// Why all three share one loop *and* one convergence test: with the
/// introspection system, an `asset.*().url()` / inline `document(..)` is just a
/// read on the introspector ([`Introspector::value`]). A newly resolved asset
/// or discovered document is therefore a `value()` answer that *changed* since
/// it was read this pass, which `constraint.validate` against the post-discovery
/// introspector catches exactly as it catches an unstable counter. So there is
/// no separate "assets settled" / "documents settled" bookkeeping — the comemo
/// constraint is the whole convergence criterion.
#[allow(clippy::too_many_arguments)]
fn compile_bundle_loop(
    ctx: &TwylaContext,
    world: Tracked<dyn World + '_>,
    template: &Module,
    traced: Tracked<Traced>,
    sink: &mut Sink,
    files: &[WrappedFile],
    resolver: &mut Resolver,
    progress: &MultiProgress,
) -> SourceResult<(Bundle, usize)> {
    let library = world.library();
    let base = StyleChain::new(&library.styles);
    let combined: Styles = [TargetElem::target.set(Bundle::target()).wrap()]
        .into_iter()
        .collect();
    let styles = base.chain(&combined);

    // The file-page rows of `documents()`, their per-document metadata lookup
    // entries, and their raw bodies are constant across the compile; build them
    // once and share into every introspector wrapper without calling `to_dict`
    // twice.
    let mut file_docs = Vec::with_capacity(files.len());
    let mut file_meta = HashMap::with_capacity(files.len());
    let mut file_bodies = HashMap::with_capacity(files.len());
    for file in files {
        let dict = file.doc.to_dict(ctx).into_value();
        file_meta
            .entry(document_meta_key(&file.doc.output))
            .or_insert_with(|| dict.clone());
        file_bodies
            .entry(document_body_key(&file.doc.output))
            .or_insert_with(|| file.doc.body.clone());
        file_docs.push(dict);
    }
    let file_docs = Arc::new(file_docs);
    let file_meta = Arc::new(file_meta);
    let file_bodies = Arc::new(file_bodies);

    // The first iteration realizes against an empty introspector; subsequent
    // ones against the previous iteration's output wrapper. We keep every output
    // wrapper so `analyze` can replay each recorded introspection across the
    // whole history on non-convergence.
    let empty_documents = IdHashMap::new();
    let empty = TwylaIntrospector::new(
        Arc::new(EmptyIntrospector),
        IdHashMap::new(),
        &empty_documents,
        file_docs.clone(),
        file_meta.clone(),
        file_bodies.clone(),
        ctx,
    );
    let mut history: Vec<TwylaIntrospector> = Vec::new();
    // Cache wrapped inline document bodies by `(output, doc_hash)` so each
    // distinct discovered inline document (body + all metadata passed to
    // `template(..)`) is wrapped at most once across fixed-point iterations
    // without ever double-wrapping or mutating the unwrapped `ResolvedDocument`
    // used for convergence comparisons.
    let mut wrapped_inline: HashMap<(String, u128), CachedInlineWrap> = HashMap::new();
    let mut document: Bundle;

    loop {
        // Wrap any newly discovered (or updated) inline documents once. Errors
        // are deferred until the fixed-point loop settles, because an
        // intermediate pass may carry preliminary inline metadata (e.g. from a
        // pending asset or `documents()` read) that stabilizes on a later pass.
        let mut pass_inline_errors: EcoVec<SourceDiagnostic> = EcoVec::new();
        let mut pass_inline_warnings: EcoVec<SourceDiagnostic> = EcoVec::new();
        let mut pass_inline_delayed: EcoVec<SourceDiagnostic> = EcoVec::new();
        {
            let empty_intro = EmptyIntrospector;
            for doc in resolver.documents() {
                let key = inline_wrap_key(doc);
                let entry = wrapped_inline.entry(key).or_insert_with(|| {
                    let mut wrap_sink = Sink::new();
                    let mut wrap_engine = Engine {
                        library,
                        world,
                        introspector: Protected::new(empty_intro.track()),
                        traced,
                        sink: wrap_sink.track_mut(),
                        route: Route::default(),
                    };
                    let result = apply_template(
                        ctx,
                        &mut wrap_engine,
                        template,
                        doc,
                        doc.extra.clone(),
                        doc.body.clone(),
                    );
                    let delayed = wrap_sink.delayed();
                    let warnings = wrap_sink.warnings();
                    CachedInlineWrap {
                        result,
                        warnings,
                        delayed,
                    }
                });
                if let Err(errs) = &entry.result {
                    pass_inline_errors.extend(errs.iter().cloned());
                }
                pass_inline_warnings.extend(entry.warnings.iter().cloned());
                pass_inline_delayed.extend(entry.delayed.iter().cloned());
            }
        }

        // Content = file pages + the inline documents, each wrapped once and
        // routed to its own bundle output, as of the last discovery pass.
        let content = build_content(files, resolver, &wrapped_inline);
        // The inline documents that content was built from: if this pass
        // collects different ones (a body that captured a value that has
        // since changed), the bundle rendered stale bodies, and must be
        // rebuilt even if nothing *read* the documents.
        let documents_in = resolver.documents_snapshot();

        let input: &TwylaIntrospector = history.last().unwrap_or(&empty);
        let constraint = comemo::Constraint::new();

        let mut subsink = Sink::new();
        {
            let mut engine = Engine {
                library,
                world,
                introspector: Protected::new((input as &dyn Introspector).track_with(&constraint)),
                traced,
                sink: subsink.track_mut(),
                route: Route::default(),
            };

            let bar = progress::phase(progress, format!("layout {}", history.len() + 1), None);
            document = Bundle::create(&mut engine, &content, styles)?;
            drop(bar);
        }

        // Resolve every asset and collect every document this realization
        // requested (recorded as introspections), growing the resolver's stores.
        let discovered = discover_requests(
            resolver,
            world,
            subsink.introspections(),
            progress,
            history.len() + 1,
        );

        // Surface the warnings of the assets this pass requested (e.g. a
        // best-effort svg minify that fell back to verbatim) — stored with
        // each cached entry and queued on every request, so a cached asset
        // warns on every compile, not just the one that built it. They go
        // straight to the parent sink: the iteration that discovers/builds an
        // asset normally does not converge, so its `subsink` is discarded. The
        // parent sink deduplicates, so each fires once per compile.
        //
        // Drained *before* a discovery error propagates: warnings queued by
        // assets requested earlier in the failing pass belong to this compile
        // (and would otherwise surface in the next one).
        for warning in resolver.take_warnings() {
            sink.warn(warning);
        }
        // Duplicate-output document conflicts are deferred until the
        // fixed-point loop settles (or hits `MAX_ITERS`), matching
        // `pass_inline_errors`: on an early pass two inline documents can
        // transiently collide when their output paths derive from a pending
        // asset URL or introspection value that diverges on the next pass.
        let pass_doc_conflicts = discovered?;

        // Rebuild the engine after `subsink.introspections()`'s borrow ends, so
        // output-derivation closures can run against the same world/library and
        // warning sink without fighting the tracked `Sink` borrow.
        {
            let mut engine = Engine {
                library,
                world,
                introspector: Protected::new((input as &dyn Introspector).track_with(&constraint)),
                traced,
                sink: subsink.track_mut(),
                route: Route::default(),
            };
            resolve_outputs(resolver, &mut engine)?;
        }

        // This iteration's output introspector: the fresh bundle introspector
        // wrapped with the *post-discovery* asset/document snapshot.
        let documents = resolver.documents_snapshot();
        let documents_settled = same_documents(&documents_in, &documents);
        let output = TwylaIntrospector::new(
            document.introspector.clone(),
            resolver.assets_snapshot(),
            &documents,
            file_docs.clone(),
            file_meta.clone(),
            file_bodies.clone(),
            ctx,
        );

        if documents_settled && constraint.validate(&output as &dyn Introspector) {
            for warning in pass_inline_warnings {
                sink.warn(warning);
            }
            if !pass_doc_conflicts.is_empty() {
                return Err(pass_doc_conflicts);
            }
            if !pass_inline_errors.is_empty() {
                return Err(pass_inline_errors);
            }
            if !pass_inline_delayed.is_empty() {
                return Err(pass_inline_delayed);
            }
            sink.extend_from_sink(subsink);
            break;
        }

        if history.len() >= MAX_ITERS - 1 {
            // Out of attempts. Replay every recorded introspection across the
            // history so each can diagnose its own non-convergence (a twyla
            // asset/document that never stabilized produces a tailored message
            // via its `Introspect::diagnose`). Mirrors `typst::compile_impl`.
            let mut introspectors = [&empty as &dyn Introspector; MAX_ITERS + 1];
            for i in 1..MAX_ITERS {
                introspectors[i] = &history[i - 1];
            }
            introspectors[MAX_ITERS] = &output;

            // Twyla's own introspections (asset URLs, documents) are
            // analyzed apart from typst's: if one of them is still unstable,
            // the output would ship a pending placeholder or a URL for a file
            // that isn't emitted, so it's an error, not a warning.
            let (twyla, typst): (Vec<Introspection>, Vec<Introspection>) = subsink
                .introspections()
                .iter()
                .cloned()
                .partition(is_twyla_introspection);
            let unstable = analyze(world, introspectors, &twyla);
            let warnings = analyze(world, introspectors, &typst);

            for warning in pass_inline_warnings {
                sink.warn(warning);
            }
            sink.extend_from_sink(subsink);
            for warning in warnings {
                sink.warn(warning);
            }
            if !pass_doc_conflicts.is_empty() {
                return Err(pass_doc_conflicts);
            }
            if !pass_inline_errors.is_empty() {
                return Err(pass_inline_errors);
            }
            if !pass_inline_delayed.is_empty() {
                return Err(pass_inline_delayed);
            }
            let mut unstable = unstable;
            if !documents_settled {
                unstable.push(
                    SourceDiagnostic::error(
                        Span::detached(),
                        "the inline documents did not stabilize within five attempts",
                    )
                    .with_hint(
                        "a `document(..)` body keeps capturing a value that changes each pass",
                    ),
                );
            }
            if !unstable.is_empty() {
                return Err(unstable
                    .into_iter()
                    .map(|mut diag| {
                        diag.severity = Severity::Error;
                        diag
                    })
                    .collect());
            }
            break;
        }

        history.push(output);
    }

    let iterations = history.len() + 1;

    // Promote delayed errors.
    let delayed = sink.delayed();
    if !delayed.is_empty() {
        return Err(delayed);
    }

    Ok((document, iterations))
}

/// Whether two document sets are equal, body for body.
fn same_documents(
    a: &IdHashMap<Arc<ResolvedDocument>>,
    b: &IdHashMap<Arc<ResolvedDocument>>,
) -> bool {
    a.len() == b.len()
        && a.iter().all(|doc| {
            b.get(doc.output.as_str())
                .is_some_and(|other| **other == **doc)
        })
}

/// Whether `introspection` is one of twyla's: an asset request, a document,
/// or a read of the document list or metadata.
fn is_twyla_introspection(introspection: &Introspection) -> bool {
    introspection.downcast::<AssetReqIntrospect>().is_some()
        || introspection
            .downcast::<ResolvedDocumentIntrospect>()
            .is_some()
        || introspection.downcast::<DocumentAtIntrospect>().is_some()
        || introspection
            .downcast::<DocumentBodyIntrospect>()
            .is_some()
        || introspection
            .downcast::<DocumentBodyAtIntrospect>()
            .is_some()
        || introspection
            .downcast::<DocumentsArrayIntrospect>()
            .is_some()
}

/// Resolve every asset and collect every document a realization requested.
///
/// Each `asset.*().url()`/`.read()` and inline `document(..)` records an
/// [`Introspection`] during realization; we replay that list to drive
/// resolution. Because the records live in the comemo-tracked [`Sink`], a
/// memoized (cached) realization still reports its assets/documents here, so
/// discovery never misses a page just because it didn't re-run.
fn discover_requests(
    resolver: &mut Resolver,
    world: Tracked<dyn World + '_>,
    introspections: &[Introspection],
    progress: &MultiProgress,
    pass: usize,
) -> SourceResult<EcoVec<SourceDiagnostic>> {
    let asset_reqs: Vec<_> = introspections
        .iter()
        .filter_map(|i| i.downcast::<AssetReqIntrospect>())
        .map(|req| &req.0)
        .collect();
    // Ends (clears) when this function returns.
    let bar = progress::phase(progress, format!("assets {pass}"), Some(asset_reqs.len()));
    let _scope = typst_timing::TimingScope::new("resolve assets");
    // Reset pass-local document/usage tracking, then prebuild grouped and
    // parallel assets before resolving each request below.
    resolver.prepare_pass(world, asset_reqs);
    // Every failing request is reported, not just the first: a failed
    // `asset.js` group fails each of its members, at each one's call site.
    // Document duplicate-output conflicts are collected separately so the loop
    // can defer them until introspection stabilizes (two inline documents
    // deriving outputs from pending asset URLs transiently collide on Pass 1).
    let mut errors = EcoVec::new();
    let mut doc_conflicts = EcoVec::new();
    for introspection in introspections {
        if let Some(req) = introspection.downcast::<AssetReqIntrospect>() {
            let resolved = resolver.resolve_asset(world, &req.0);
            bar.inc(1);
            if let Err(errs) = resolved {
                errors.extend(errs);
            }
        } else if let Some(req) = introspection.downcast::<ResolvedDocumentIntrospect>()
            && let Err(errs) = resolver.collect_document(&req.0)
        {
            doc_conflicts.extend(errs);
        }
    }
    if errors.is_empty() {
        Ok(doc_conflicts)
    } else {
        Err(errors)
    }
}

fn resolve_outputs(resolver: &mut Resolver, engine: &mut Engine) -> SourceResult<()> {
    resolver.resolve_outputs(|func, asset, span| {
        let ext = Str::from(asset.built.ext.as_deref().unwrap_or("bin"));
        let stem = Str::from(asset.built.stem.as_deref().unwrap_or(""));
        let value = func.call(
            engine,
            Context::none().track(),
            [Str::from(asset.built.sha256_hex().as_str()), ext, stem],
        )?;
        let path: Str = value.cast().map_err(|err| hinted_error(span, err))?;
        Ok(path.to_string())
    })
}

fn hinted_error(span: Span, err: HintedString) -> EcoVec<SourceDiagnostic> {
    let mut diag = SourceDiagnostic::error(span, err.message().clone());
    for hint in err.hints() {
        diag = diag.with_hint(hint.clone());
    }
    eco_vec![diag]
}

/// A page's twyla `document` fields as read off its style chains, later
/// chains overriding earlier ones. See [`harvest_metadata`].
struct Harvest {
    output: DocumentOutput,
    title: Option<Content>,
    date: Option<typst::foundations::Datetime>,
    description: Option<Content>,
    kind: Option<EcoString>,
    extra: Option<Value>,
    draft: bool,
    redirect: Option<Redirect>,
    redirect_status: RedirectStatus,
}

impl Default for Harvest {
    fn default() -> Self {
        Self {
            output: DocumentOutput::Auto,
            title: None,
            date: None,
            description: None,
            kind: None,
            extra: None,
            draft: false,
            redirect: None,
            redirect_status: RedirectStatus(302),
        }
    }
}

impl Harvest {
    fn absorb(&mut self, cs: StyleChain) {
        if cs.has(TwylaDocument::output) {
            self.output = cs.get_cloned(TwylaDocument::output);
        }
        if cs.has(TwylaDocument::title) {
            self.title = cs.get_cloned(TwylaDocument::title);
        }
        if cs.has(TwylaDocument::date) {
            self.date = cs.get_cloned(TwylaDocument::date);
        }
        if cs.has(TwylaDocument::description) {
            self.description = cs.get_cloned(TwylaDocument::description);
        }
        if cs.has(TwylaDocument::kind) {
            self.kind = cs.get_cloned(TwylaDocument::kind).custom();
        }
        if cs.has(TwylaDocument::extra) {
            self.extra = Some(cs.get_cloned(TwylaDocument::extra));
        }
        self.draft = cs.get(TwylaDocument::draft);
        if cs.has(TwylaDocument::redirect) {
            self.redirect = cs.get_cloned(TwylaDocument::redirect);
        }
        self.redirect_status = cs.get(TwylaDocument::redirect_status);
    }
}

/// Call `f` with the styles in force at the very end of `content`: its
/// [`StyledElem`] layers along the path to its last piece. A top-level
/// `#set` rule styles everything after it in the file, so this chain carries
/// every file-level rule even when no content follows them.
fn with_tail_styles(content: &Content, styles: StyleChain, f: &mut dyn FnMut(StyleChain)) {
    if let Some(styled) = content.to_packed::<StyledElem>() {
        return with_tail_styles(&styled.child, styles.chain(&styled.styles), f);
    }
    if let Some(seq) = content.to_packed::<SequenceElem>()
        && let Some(last) = seq.children.last()
    {
        return with_tail_styles(last, styles, f);
    }
    f(styles)
}

/// Harvest each page's twyla `document` fields from its body's resolved style
/// chain.
fn harvest_metadata(
    ctx: &TwylaContext,
    engine: &mut Engine,
    id: FileId,
    body: Content,
) -> SourceResult<(ResolvedDocument, bool)> {
    let base = StyleChain::new(&engine.library.styles);
    let target = TargetElem::target.set(Target::Bundle).wrap();
    let styles = base.chain(&target);

    // Documents are top-level siblings sharing the bundle base chain, so every
    // body realizes under the same `outside` styles.
    let style_map = styles.to_map().outside();
    let styles = StyleChain::new(&style_map);

    let arenas = Arenas::default();
    let mut info = DocumentInfo::default();
    let children = (engine.library.routines.realize)(
        RealizationKind::Document { info: &mut info },
        engine,
        &mut Locator::root().split(),
        &arenas,
        &body,
        styles,
    )?;

    // Read twyla's `document` fields off the folded child style chains.
    // Each top-of-file `#set document(..)` applies to subsequent siblings,
    // so any realized child carries the page-level values. A file holding
    // nothing but `#set document(..)` realizes to no children at all, so the
    // styles in force at the very end of the body are read too.
    let mut fields = Harvest::default();
    for (_, cs) in &children {
        fields.absorb(*cs);
    }
    with_tail_styles(&body, styles, &mut |cs| fields.absorb(cs));
    let Harvest {
        output,
        title,
        date,
        description,
        kind,
        extra,
        draft,
        redirect,
        redirect_status,
    } = fields;
    // An explicit `output` is resolved relative to the source's folder stem
    // (leading `/` = bundle root); an `auto` output derives from the source path.
    let source = id.vpath().get_with_slash();
    let has_extra = extra.is_some();
    let mut doc = ResolvedDocument {
        output: String::new(),
        title,
        date,
        description,
        kind: kind
            .unwrap_or_else(|| EcoString::from(ctx.default_kind(id.vpath().get_with_slash()))),
        extra: extra.unwrap_or(Value::None),
        draft,
        redirect,
        redirect_status,
        body,
        source: Some(id),
        span: DeclSpan(Span::detached()),
    };
    let output = match output {
        DocumentOutput::Fixed(raw) => ctx.resolve_document_output(source, &raw).map_err(|msg| {
            eco_vec![SourceDiagnostic::error(
                Span::detached(),
                eco_format!("in {source}: {msg}"),
            )]
        })?,
        DocumentOutput::Derive(func) => {
            let stem = std::path::Path::new(source)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("");
            let raw = derive_output(engine, Span::detached(), &func, &doc, stem)?;
            ctx.resolve_document_output(source, &raw).map_err(|msg| {
                eco_vec![SourceDiagnostic::error(
                    Span::detached(),
                    eco_format!("in {source}: {msg}"),
                )]
            })?
        }
        DocumentOutput::Auto => ctx.default_document_output(source),
    };
    doc.output = output;
    Ok((doc, has_extra))
}

struct CachedInlineWrap {
    result: SourceResult<Content>,
    warnings: EcoVec<SourceDiagnostic>,
    delayed: EcoVec<SourceDiagnostic>,
}

fn inline_wrap_key(doc: &ResolvedDocument) -> (String, u128) {
    (doc.output.clone(), typst_utils::hash128(doc))
}

/// The bundle content for the current loop iteration: each template-wrapped
/// file page styled with its resolved metadata and routed to its own document,
/// plus each discovered inline document styled and wrapped the same way.
fn build_content(
    files: &[WrappedFile],
    resolver: &Resolver,
    wrapped_inline: &HashMap<(String, u128), CachedInlineWrap>,
) -> Content {
    let mut bodies = Vec::new();
    for file in files {
        bodies.push(wrap_document(&file.doc.output, file.wrapped.clone()));
    }
    for doc in resolver.documents() {
        let entry = wrapped_inline
            .get(&inline_wrap_key(doc))
            .expect("inline document wrapped before build_content");
        let wrapped = entry.result.as_ref().unwrap_or(&doc.body);
        bodies.push(discovered_sibling(doc, wrapped));
    }
    Content::sequence(bodies)
}

/// Wrap a discovered document as a routed sibling, re-applying its metadata to
/// the template-wrapped body as a style map so `#context document.*` resolves
/// inside both the template and the body exactly as on a full-file page.
fn discovered_sibling(doc: &ResolvedDocument, wrapped: &Content) -> Content {
    wrap_document(
        &doc.output,
        wrapped.clone().styled_with_map(metadata_styles(doc)),
    )
}

/// Every twyla `document` field of `doc` as a style map, so `#context
/// document.*` reads them back on a body (or outer template wrapper) that
/// doesn't set them itself.
fn metadata_styles(doc: &ResolvedDocument) -> Styles {
    let mut styles = Styles::new();
    // Shown in root-absolute form (user-presentation boundary); routing and
    // child-anchor resolution tolerate / strip the leading slash. See
    // `build_content`.
    styles.set(
        TwylaDocument::output,
        DocumentOutput::Fixed(present_output(&doc.output).into()),
    );
    // Internal normalized (no-leading-slash) output path for current-page
    // introspection and relative child anchoring. Not bound in the global
    // scope, so user `#set document(output: ..)` rules can never overwrite it.
    styles.set(
        TwylaCurrentDocument::output,
        Some(EcoString::from(doc.output.as_str())),
    );
    styles.set(TwylaDocument::title, doc.title.clone());
    styles.set(TwylaDocument::date, doc.date);
    styles.set(TwylaDocument::description, doc.description.clone());
    styles.set(TwylaDocument::kind, Smart::Custom(doc.kind.clone()));
    styles.set(TwylaDocument::extra, doc.extra.clone());
    styles.set(TwylaDocument::draft, doc.draft);
    styles.set(TwylaDocument::redirect, doc.redirect.clone());
    styles.set(TwylaDocument::redirect_status, doc.redirect_status);
    styles
}

/// Wrap one page body in the native [`DocumentElem`] that typst-bundle routes to
/// its own output file (keyed by `output`).
fn wrap_document(output: &str, body: Content) -> Content {
    let path = BundlePath::new(VirtualPath::new(output).unwrap()).unwrap();
    DocumentElem::new(path, body).pack()
}

/// Deduplicate diagnostics. Mirrors `typst::deduplicate`.
fn deduplicate(mut diags: EcoVec<SourceDiagnostic>) -> EcoVec<SourceDiagnostic> {
    let mut unique = HashSet::new();
    diags.retain(|diag| {
        let hash = typst_utils::hash128(&(&diag.span, &diag.message));
        unique.insert(hash)
    });
    diags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::RenderWorld;
    use crate::resolver::Resolver;
    use twyla_core::project::TwylaContext;

    /// First-page HTML from one compile of a one-file site (tempdir harness,
    /// mirrors `crate::asset::tests`).
    fn compile_main(body: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("content")).unwrap();
        std::fs::write(dir.path().join("content/main.typ"), body).unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();
        outputs.docs().next().unwrap().html.clone()
    }

    /// A full-file page can read its own *derived* output via `#context
    /// document.output`. Without `build_content` re-applying the derived value
    /// onto the page body, this read sees only the `auto` default (the
    /// derivation lives Rust-side in `harvest_doc`). `content/main.typ` derives
    /// to `index.html`.
    #[test]
    fn page_reads_its_derived_output() {
        let html = compile_main("#context document.output");
        assert!(
            html.contains("index.html"),
            "page did not see its derived output (regressed to `auto`?):\n{html}"
        );
    }

    /// Every output of one compile of a one-file site.
    fn compile_outputs(body: &str) -> crate::render::Outputs {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("content")).unwrap();
        std::fs::write(dir.path().join("content/main.typ"), body).unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        world.compile_bundle(&mut resolver).unwrap()
    }

    /// HTML of one specific output (by bundle key).
    fn doc_html(outputs: &crate::render::Outputs, key: &str) -> String {
        match outputs.get(key) {
            Some(crate::render::Output::Doc(d)) => d.html.clone(),
            other => panic!("output {key:?} not a document: {other:?}"),
        }
    }

    /// Static `document.url()` (no self) returns the current page's URL, built
    /// from its derived output + the site `base_url`. `content/main.typ` →
    /// output `index.html` → `https://example.com/`.
    #[test]
    fn current_page_url_is_derived() {
        let html = compile_main("#context document.url()");
        assert!(
            html.contains("https://example.com/"),
            "static document.url() did not resolve to the page URL:\n{html}"
        );
        assert!(
            !html.contains("__twyla-doc-pending__"),
            "doc-url placeholder leaked into output:\n{html}"
        );
    }

    /// An inline document *consumed by `.url()`* — never shown — is still
    /// discovered and emitted as its own output, and the method returns its URL
    /// (`base_url` + output). The reverse of show-driven discovery: here the
    /// element is swallowed before realization, so `.url()` must report it.
    #[test]
    fn document_consumed_by_url_is_still_emitted() {
        let outputs = compile_outputs(
            "#context html.elem(\"iframe\", attrs: (\n  \
               src: document(output: \"sub/index.html\")[Sub body].url(),\n))",
        );

        let sub = doc_html(&outputs, "sub/index.html");
        assert!(sub.contains("Sub body"), "sub body missing:\n{sub}");

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("https://example.com/sub/"),
            "iframe src not resolved to the sub URL:\n{main}"
        );
    }

    /// An inline document with `output: auto` is anonymous but stable: it gets
    /// a fingerprinted root output instead of colliding with its parent page.
    #[test]
    fn inline_document_auto_gets_a_fingerprinted_output() {
        let outputs = compile_outputs(
            "#context html.elem(\"iframe\", attrs: (\n  \
               src: document(output: auto)[Auto child body].url(),\n))",
        );

        let children: Vec<_> = outputs
            .docs()
            .filter(|doc| doc.output_path.starts_with("assets/document-"))
            .collect();
        assert_eq!(
            children.len(),
            1,
            "unexpected auto documents: {children:#?}"
        );
        let child = children[0];
        assert!(
            child.output_path.ends_with(".html"),
            "auto document is not HTML: {}",
            child.output_path
        );
        assert!(
            child.html.contains("Auto child body"),
            "auto child body missing:\n{}",
            child.html
        );

        let parent = doc_html(&outputs, "index.html");
        assert!(
            parent.contains(&format!(
                "https://example.com/{}",
                child.output_path.trim_end_matches("index.html")
            )),
            "parent does not link to auto child {}:\n{parent}",
            child.output_path
        );
    }

    /// Document output callbacks receive the same `(hash, ext, stem)` tuple as
    /// assets. Inline documents have no source stem.
    #[test]
    fn inline_document_output_callback_receives_hash_ext_and_empty_stem() {
        let outputs = compile_outputs(
            "#document(output: (hash, ext, stem) => {\n  \
               assert.eq(stem, \"\")\n  \
               \"/previews/\" + hash.slice(0, 8) + \".\" + ext\n\
             })[Callback child]",
        );

        let child = outputs
            .docs()
            .find(|doc| doc.output_path.starts_with("previews/"))
            .expect("callback-derived document");
        let fingerprint = child
            .output_path
            .strip_prefix("previews/")
            .and_then(|path| path.strip_suffix(".html"))
            .unwrap_or("");
        assert!(
            fingerprint.len() == 8 && fingerprint.chars().all(|c| c.is_ascii_hexdigit()),
            "unexpected callback output: {}",
            child.output_path
        );
        assert!(child.html.contains("Callback child"));
    }

    /// Full-file callbacks preserve the source-derived stem argument.
    #[test]
    fn full_file_document_output_callback_receives_source_stem() {
        let outputs = compile_outputs(
            "#set document(output: (hash, ext, stem) => \
               \"/generated/\" + stem + \"-\" + hash.slice(0, 8) + \".\" + ext)\n\
             Full callback page",
        );

        let page = outputs
            .docs()
            .find(|doc| doc.output_path.starts_with("generated/main-"))
            .expect("callback-routed full-file page");
        assert!(
            page.output_path.ends_with(".html"),
            "unexpected callback output: {}",
            page.output_path
        );
    }

    /// Dedup, the property Sam called out: a document that is BOTH shown inline
    /// AND `.url()`'d (here twice) — all targeting one `output` — is emitted
    /// exactly once, and the compile still converges. Discovery dedups by
    /// `output` (in the resolver) and the output map is keyed by path, so
    /// neither repeated `.url()` calls nor show+url duplicate it.
    #[test]
    fn url_and_show_discovery_dedup_to_one_output() {
        let outputs = compile_outputs(
            "#document(output: \"dup/index.html\")[Dup body]\n\
             #context document(output: \"dup/index.html\")[Dup body].url()\n\
             #context document(output: \"dup/index.html\")[Dup body].url()",
        );

        let dups = outputs
            .docs()
            .filter(|d| d.output_path == "dup/index.html")
            .count();
        assert_eq!(dups, 1, "document emitted {dups} times, expected exactly 1");
    }

    /// The user-presentation boundary: a page reads its own output as a
    /// root-absolute string (`/index.html`), and a `documents()` entry's
    /// `output` field is likewise `/`-prefixed — while the file is still routed
    /// and written under the no-slash key (`index.html`). Mirrors how a URL is
    /// root-absolute; the slash exists only in user-facing values.
    #[test]
    fn output_is_presented_root_absolute() {
        // `#context document.output` for the current page.
        let html = compile_main("#context document.output");
        assert!(
            html.contains("/index.html"),
            "document.output not shown root-absolute (`/index.html`):\n{html}"
        );

        // A `documents()` entry's `output` field, for the same page.
        let listed = compile_main(
            "#context {\n  \
               for d in documents() [#d.output]\n\
             }",
        );
        assert!(
            listed.contains("/index.html"),
            "documents() entry `output` not root-absolute:\n{listed}"
        );

        // The output is nonetheless routed/written under the no-slash key.
        let outputs = compile_outputs("hello");
        assert!(
            outputs.get("index.html").is_some(),
            "page not routed to the no-slash key `index.html`"
        );
        assert!(
            outputs.get("/index.html").is_none(),
            "page leaked a slash-prefixed key into the output map"
        );
    }

    /// A *relative* inline `document(output:)` still anchors on the enclosing
    /// page's output directory even though that anchor is now carried on the
    /// chain in root-absolute form (`/blog/index.html`): `resolve_output` skips
    /// the empty leading segment. `content/blog/main.typ` → `blog/` anchor, so
    /// `output: "extra.html"` lands at the no-slash key `blog/extra.html`.
    #[test]
    fn relative_child_output_resolves_under_slashed_anchor() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content/blog")).unwrap();
        std::fs::write(
            dir.path().join("content/blog/main.typ"),
            "#document(output: \"extra.html\")[Extra body]",
        )
        .unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();

        assert!(
            outputs.get("blog/extra.html").is_some(),
            "relative child output did not resolve under the slashed anchor"
        );
    }

    #[test]
    fn source_is_exposed_on_document_and_documents() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content/blog")).unwrap();
        std::fs::write(
            dir.path().join("content/main.typ"),
            concat!(
                "#context [SELF:",
                "#document.source()",
                "|",
                "#for d in documents() [#(d.output + \"=\" + d.source + \";\")]",
                "]\n",
            ),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("content/blog/post.typ"),
            concat!(
                "#context [\n",
                "  POST:#document.source()\n",
                "  INLINE:#document(output: \"note.html\")[Note].source()\n",
                "]\n",
            ),
        )
        .unwrap();

        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();

        let index_html = match outputs.get("index.html") {
            Some(crate::output::Output::Doc(d)) => &d.html,
            other => panic!("expected index.html doc, got {other:?}"),
        };
        assert!(
            index_html.contains("SELF:/content/main.typ"),
            "document.source() missing on main.typ:\n{index_html}"
        );
        assert!(
            index_html.contains("/index.html=/content/main.typ;"),
            "documents() missing source for main.typ:\n{index_html}"
        );
        assert!(
            index_html.contains("/blog/post/index.html=/content/blog/post.typ;"),
            "documents() missing source for blog/post.typ:\n{index_html}"
        );
        assert!(
            index_html.contains("/blog/post/note.html=/content/blog/post.typ;"),
            "documents() missing source for inline document:\n{index_html}"
        );

        let post_html = match outputs.get("blog/post/index.html") {
            Some(crate::output::Output::Doc(d)) => &d.html,
            other => panic!("expected blog/post/index.html doc, got {other:?}"),
        };
        assert!(
            post_html.contains("POST:/content/blog/post.typ"),
            "document.source() missing on blog/post.typ:\n{post_html}"
        );
        assert!(
            post_html.contains("INLINE:/content/blog/post.typ"),
            "inline doc.source() missing on blog/post.typ:\n{post_html}"
        );
        assert!(
            outputs.get("blog/post/note.html").is_some(),
            "calling .source() on an inline document should register it for emission"
        );
    }

    #[test]
    fn external_template_inline_document_reports_none_source() {
        let dir = tempfile::tempdir().unwrap();
        let tpl = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        std::fs::write(
            tpl.path().join("lib.typ"),
            concat!(
                "#let template(body, kind: none, source: none) = if kind == \"root\" [\n",
                "  #body\n",
                "  #context [TPL:#repr(document(output: \"/from-tpl.html\")[Hi].source())]\n",
                "] else [\n",
                "  ARG:#repr(source)\n",
                "  #body\n",
                "]\n",
            ),
        )
        .unwrap();
        std::fs::write(dir.path().join("content/main.typ"), "Hello").unwrap();

        let mut ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        ctx.template = Some(tpl.path().canonicalize().unwrap());
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();

        let index_html = match outputs.get("index.html") {
            Some(crate::output::Output::Doc(d)) => &d.html,
            other => panic!("expected index.html doc, got {other:?}"),
        };
        assert!(
            index_html.contains("TPL:none"),
            "external template inline document leaked internal path:\n{index_html}"
        );
        let inline_html = match outputs.get("from-tpl.html") {
            Some(crate::output::Output::Doc(d)) => &d.html,
            other => panic!("expected from-tpl.html doc, got {other:?}"),
        };
        assert!(
            inline_html.contains("ARG:none"),
            "external template inline document leaked internal path via source arg:\n{inline_html}"
        );
    }

    fn compile_main_err(body: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("content")).unwrap();
        std::fs::write(dir.path().join("content/main.typ"), body).unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        match world.compile_bundle(&mut resolver) {
            Ok(_) => panic!("expected compile error"),
            Err(err) => format!("{err:#}"),
        }
    }

    #[test]
    fn document_body_current_page_file_and_inline() {
        let outputs = compile_outputs(concat!(
            "Alpha beta gamma.\n",
            "#context {\n",
            "  let b = document.body()\n",
            "  if b != none [SELF:#plain-text(b).trim()]\n",
            "}\n",
            "#document(output: \"note.html\")[\n",
            "  Delta epsilon.\n",
            "  #context {\n",
            "    let b = document.body()\n",
            "    if b != none [INLINE_SELF:#plain-text(b).trim()]\n",
            "  }\n",
            "]\n",
        ));

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("SELF:Alpha beta gamma."),
            "document.body() for current file page failed:\n{main}"
        );

        let note = doc_html(&outputs, "note.html");
        assert!(
            note.contains("INLINE_SELF:Delta epsilon."),
            "document.body() for current inline page failed:\n{note}"
        );
    }

    #[test]
    fn document_body_from_documents_dicts_and_paths() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content/blog")).unwrap();
        std::fs::write(
            dir.path().join("content/blog/post.typ"),
            concat!(
                "#set document(title: \"Post One\", kind: \"post\")\n",
                "Hello *blog* world!\n",
            ),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("content/main.typ"),
            concat!(
                "#document(output: \"aside.html\")[Aside content here.]\n",
                "#context {\n",
                "  for d in documents() {\n",
                "    assert(\"body\" not in d)\n",
                "    if d.output != \"/index.html\" {\n",
                "      let b = document.body(d)\n",
                "      if b != none [DICT:#(d.output)=#(plain-text(b).trim())|]\n",
                "    }\n",
                "  }\n",
                "  let slash = document.body(\"/blog/post/index.html\")\n",
                "  let noslash = document.body(\"blog/post/index.html\")\n",
                "  let missing = document.body(\"/no/such/page.html\")\n",
                "  [SLASH:#if slash != none { plain-text(slash).trim() }|]\n",
                "  [NOSLASH:#if noslash != none { plain-text(noslash).trim() }|]\n",
                "  [MISSING:#repr(missing)|]\n",
                "}\n",
            ),
        )
        .unwrap();

        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("DICT:/blog/post/index.html=Hello blog world!|"),
            "document.body(d) missing file page body:\n{main}"
        );
        assert!(
            main.contains("DICT:/aside.html=Aside content here.|"),
            "document.body(d) missing inline document body:\n{main}"
        );
        assert!(
            main.contains("SLASH:Hello blog world!|"),
            "document.body(\"/blog/post/index.html\") failed:\n{main}"
        );
        assert!(
            main.contains("NOSLASH:Hello blog world!|"),
            "document.body(\"blog/post/index.html\") failed:\n{main}"
        );
        assert!(
            main.contains("MISSING:none|"),
            "unknown path did not return none:\n{main}"
        );
    }

    #[test]
    fn document_body_dict_short_circuit_overrides() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content/blog")).unwrap();
        std::fs::write(
            dir.path().join("content/blog/post.typ"),
            "Original post body.",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("content/main.typ"),
            concat!(
                "#context {\n",
                "  let d = documents().find(x => x.output == \"/blog/post/index.html\")\n",
                "  let overridden = document.body((..d, body: [Custom override]))\n",
                "  let suppressed = document.body((..d, body: none))\n",
                "  let synthetic = document.body((body: [Synthetic only]))\n",
                "  let synthetic_none = document.body((body: none))\n",
                "  [OVER:#plain-text(overridden)]\n",
                "  [SUPP:#repr(suppressed)]\n",
                "  [SYN:#plain-text(synthetic)]\n",
                "  [SYNNONE:#repr(synthetic_none)]\n",
                "}\n",
            ),
        )
        .unwrap();

        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("OVER:Custom override"),
            "override body short-circuit failed:\n{main}"
        );
        assert!(
            main.contains("SUPP:none"),
            "body: none short-circuit failed:\n{main}"
        );
        assert!(
            main.contains("SYN:Synthetic only"),
            "synthetic dict body short-circuit failed:\n{main}"
        );
        assert!(
            main.contains("SYNNONE:none"),
            "synthetic dict body: none short-circuit failed:\n{main}"
        );
    }

    #[test]
    fn inline_document_body_registers_for_emission() {
        let outputs = compile_outputs(concat!(
            "#context {\n",
            "  let a = document(output: \"method.html\")[Method inline body]\n",
            "  let b = document(output: \"static.html\")[Static inline body]\n",
            "  [M:#plain-text(a.body())]\n",
            "  [S:#plain-text(document.body(b))]\n",
            "}\n",
        ));

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("M:Method inline body"),
            "inline_doc.body() did not return body:\n{main}"
        );
        assert!(
            main.contains("S:Static inline body"),
            "document.body(inline_doc) did not return body:\n{main}"
        );
        assert!(
            doc_html(&outputs, "method.html").contains("Method inline body"),
            "inline_doc.body() did not register inline document for emission"
        );
        assert!(
            doc_html(&outputs, "static.html").contains("Static inline body"),
            "document.body(inline_doc) did not register inline document for emission"
        );
    }

    #[test]
    fn document_body_returns_raw_body_without_template_chrome() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        std::fs::create_dir_all(dir.path().join("templates")).unwrap();
        std::fs::write(
            dir.path().join("templates/lib.typ"),
            concat!(
                "#let template(body) = [\n",
                "  CHROME_HEADER\n",
                "  #body\n",
                "  #context {\n",
                "    let b = document.body()\n",
                "    if b != none [RAW:#plain-text(b).trim()]\n",
                "  }\n",
                "]\n",
            ),
        )
        .unwrap();
        std::fs::write(dir.path().join("content/main.typ"), "Pure page prose.").unwrap();

        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("RAW:Pure page prose."),
            "template document.body() did not return raw page body:\n{main}"
        );
        assert!(
            !main.contains("RAW:CHROME_HEADER"),
            "template document.body() unexpectedly included template chrome:\n{main}"
        );
    }

    #[test]
    fn document_body_invalid_targets_error_cleanly() {
        let non_doc_content = compile_main_err("#context document.body([not a document])");
        assert!(
            non_doc_content.contains("expected a `document(..)` element"),
            "unexpected error for non-document content:\n{non_doc_content}"
        );

        let missing_keys = compile_main_err("#context document.body((foo: 1))");
        assert!(
            missing_keys.contains("`body` or `output`"),
            "unexpected error for dict missing keys:\n{missing_keys}"
        );

        let bad_body_type = compile_main_err("#context document.body((body: 123))");
        assert!(
            bad_body_type.contains("expected `body` in document dictionary to be content or none"),
            "unexpected error for non-content body key:\n{bad_body_type}"
        );

        let bad_output_type = compile_main_err("#context document.body((output: 42))");
        assert!(
            bad_output_type.contains("expected `output` in document dictionary to be a string"),
            "unexpected error for non-string output key:\n{bad_output_type}"
        );

        let wrong_arg_type = compile_main_err("#context document.body(123)");
        assert!(
            wrong_arg_type.contains("expected"),
            "unexpected error for integer argument:\n{wrong_arg_type}"
        );
    }

    /// Compile a multi-file tempdir project with a minimal HTML root template
    /// (`html.html(html.body(body))`) so `typst-html` does not inject its
    /// synthetic `FootnoteContainer` (which queries `DocumentIntrospection`),
    /// allowing exact assertion of Twyla's own fixed-point iteration counts.
    fn compile_raw_project(files: &[(&str, &str)]) -> (CompiledBundle, crate::render::Outputs) {
        let dir = tempfile::tempdir().unwrap();
        let mut has_template = false;
        for (rel, body) in files {
            if *rel == "templates/lib.typ" {
                has_template = true;
            }
            let full = dir.path().join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&full, body).unwrap();
        }
        if !has_template {
            std::fs::create_dir_all(dir.path().join("templates")).unwrap();
            std::fs::write(
                dir.path().join("templates/lib.typ"),
                "#let template(body) = html.html(html.body(body))\n",
            )
            .unwrap();
        }
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let compiled = world
            .compile_bundle_raw(&mut resolver)
            .expect("compile_bundle_raw should succeed");

        let mut render_resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut render_resolver).unwrap();
        (compiled, outputs)
    }

    /// Pass-1 fallback saves a full fixed-point iteration in the real-world
    /// pagination pattern: a file page reads `document.body()` to emit an
    /// inline page whose body uses an asset (`asset.raw(..).url()`) and reads
    /// its own `document.body()` / `document.url()` / `document.source()`.
    /// Because `document.body()` resolves on Pass 1 via `fallback_output`, the
    /// inline page is discovered on Pass 1, its asset is discovered on Pass 2,
    /// and the bundle converges in 3 iterations (instead of 4).
    #[test]
    fn document_body_pass_one_fallback_saves_iteration_with_inline_assets() {
        let (compiled, outputs) = compile_raw_project(&[(
            "content/main.typ",
            concat!(
                "Paginated source prose.\n",
                "#context {\n",
                "  let b = document.body()\n",
                "  if b != none {\n",
                "    let p = document(output: \"page-2.html\")[\n",
                "      From parent: #plain-text(b).trim()\n",
                "      #context [\n",
                "        |ASSET:#asset.raw(\"hello\", extension: \"txt\").url()\n",
                "        |SELF_URL:#document.url()\n",
                "        |SELF_SRC:#document.source()\n",
                "        |SELF_BODY:#if document.body() != none { plain-text(document.body()).trim() }\n",
                "      ]\n",
                "    ]\n",
                "    [LINK:#p.url()|PARENT_URL:#document.url()|PARENT_SRC:#document.source()]\n",
                "  }\n",
                "}\n",
            ),
        )]);

        assert_eq!(
            compiled.iterations, 3,
            "file page emitting inline doc with asset via document.body() should converge in 3 passes (was 4), took {}",
            compiled.iterations
        );
        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains(
                "LINK:https://example.com/page-2.html|PARENT_URL:https://example.com/|PARENT_SRC:/content/main.typ"
            ),
            "unexpected host HTML:\n{main}"
        );
        let page2 = doc_html(&outputs, "page-2.html");
        assert!(
            page2.contains("From parent: Paginated source prose."),
            "inline page missing parent body text:\n{page2}"
        );
        assert!(
            page2.contains("|SELF_URL:https://example.com/page-2.html")
                && page2.contains("|SELF_SRC:/content/main.typ")
                && page2.contains("|SELF_BODY:From parent: Paginated source prose."),
            "inline page self metadata/body failed:\n{page2}"
        );
        assert!(
            page2.contains("|ASSET:https://example.com/assets/") && !page2.contains("__twyla-asset-pending__"),
            "inline page asset URL did not resolve:\n{page2}"
        );
    }

    /// Explicitly relocated contexts (`counter(..).display(.., at: <other-page>)`)
    /// replace the context's `Location` while keeping the caller's styles.
    /// Checking `introspector.path(location)` before `fallback_output` ensures
    /// `document.url()`, `document.source()`, and `document.body()` resolve to
    /// the target page rather than the caller page.
    #[test]
    fn relocated_context_resolves_target_page_url_source_and_body() {
        let (_, outputs) = compile_raw_project(&[
            (
                "content/other.typ",
                concat!(
                    "Other page prose.\n",
                    "#metadata(\"marker\") <other-page>\n",
                ),
            ),
            (
                "content/main.typ",
                concat!(
                    "Main page prose.\n",
                    "#context {\n",
                    "  if query(<other-page>).len() > 0 {\n",
                    "    counter(\"reloc\").display(\n",
                    "      _ => {\n",
                    "        let b = document.body()\n",
                    "        [RELOC_URL:#document.url()|RELOC_SRC:#document.source()|RELOC_BODY:#if b != none { plain-text(b).trim() }]\n",
                    "      },\n",
                    "      at: <other-page>,\n",
                    "    )\n",
                    "  }\n",
                    "  [|CALLER_URL:#document.url()|CALLER_SRC:#document.source()]\n",
                    "}\n",
                ),
            ),
        ]);

        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains(
                "RELOC_URL:https://example.com/other/|RELOC_SRC:/content/other.typ|RELOC_BODY:Other page prose."
            ),
            "relocated context did not resolve target page's url/source/body:\n{main}"
        );
        assert!(
            main.contains("|CALLER_URL:https://example.com/|CALLER_SRC:/content/main.typ"),
            "caller context after relocated display broke:\n{main}"
        );
    }

    /// During `harvest_metadata`, `TwylaCurrentDocument::output` is unset so
    /// `document.body()` returns `none`, `document.source()` returns `none`,
    /// and `document.url()` returns the pending placeholder (identical to
    /// before Pass-1 optimization).
    #[test]
    fn harvest_metadata_keeps_pending_current_document_semantics() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        std::fs::write(
            dir.path().join("content/main.typ"),
            concat!(
                "#set document(title: \"Harvest Check\")\n",
                "Harvest prose.\n",
                "#context {\n",
                "  let b = document.body()\n",
                "  let u = document.url()\n",
                "  let s = document.source()\n",
                "  if b == none {\n",
                "    assert.eq(u, \"/__twyla-doc-pending__\")\n",
                "    assert.eq(s, none)\n",
                "    [HARVEST_PENDING]\n",
                "  } else {\n",
                "    [RENDERED:#u|#s|#plain-text(b).trim()]\n",
                "  }\n",
                "}\n",
            ),
        )
        .unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();
        let mut resolver = Resolver::new(&world.ctx);
        let outputs = world.compile_bundle(&mut resolver).unwrap();
        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("RENDERED:https://example.com/|/content/main.typ|Harvest prose."),
            "unexpected main HTML:\n{main}"
        );
        assert!(
            !main.contains("HARVEST_PENDING"),
            "harvest branch leaked into rendered HTML:\n{main}"
        );
    }

    /// `#set document(output: "custom.html")`, `#set document(output: (h, e, s) => ...)`,
    /// and transcluding a cloned body containing `#set document(output: ...)`
    /// must NOT clobber current-page `document.body()`, `document.url()`,
    /// `document.source()`, or relative child anchoring.
    #[test]
    fn custom_and_derived_output_rules_do_not_clobber_current_document() {
        // 1. Relative string `#set document(output: "custom.html")`.
        let (_, outputs_fixed) = compile_raw_project(&[(
            "content/blog/post.typ",
            concat!(
                "#set document(output: \"custom.html\")\n",
                "Custom output prose.\n",
                "#context [URL:#document.url()|SRC:#document.source()|BODY:#if document.body() != none { plain-text(document.body()).trim() }]\n",
            ),
        )]);
        let custom = doc_html(&outputs_fixed, "blog/custom.html");
        assert!(
            custom.contains(
                "URL:https://example.com/blog/custom.html|SRC:/content/blog/post.typ|BODY:Custom output prose."
            ),
            "fixed relative output broke current-page introspection:\n{custom}"
        );

        // 2. Callback `#set document(output: (h, e, s) => ...)`.
        let (_, outputs_cb) = compile_raw_project(&[(
            "content/blog/derived.typ",
            concat!(
                "#set document(output: (h, e, s) => \"/gen/\" + s + \"-\" + h.slice(0, 8) + \".\" + e)\n",
                "Derived output prose.\n",
                "#context [URL:#document.url()|SRC:#document.source()|BODY:#if document.body() != none { plain-text(document.body()).trim() }]\n",
            ),
        )]);
        let derived = outputs_cb
            .docs()
            .find(|d| d.output_path.starts_with("gen/derived-"))
            .expect("derived output page");
        assert!(
            derived.html.contains(&format!(
                "URL:https://example.com/{}|SRC:/content/blog/derived.typ|BODY:Derived output prose.",
                derived.output_path
            )),
            "derived output callback broke current-page introspection:\n{}",
            derived.html
        );

        // 3. Relative inline child on a page with a derived output callback anchors properly,
        //    and transcluding a cloned body that contains `#set document(output: ...)`
        //    does not clobber the enclosing page's current-document identity.
        let (_, outputs_clone) = compile_raw_project(&[
            (
                "content/other.typ",
                concat!(
                    "#set document(output: \"renamed.html\")\n",
                    "Other prose.\n",
                    "#context [INSIDE:#document.url()|#document.source()]\n",
                ),
            ),
            (
                "content/main.typ",
                concat!(
                    "Main prose.\n",
                    "#context {\n",
                    "  let b = document.body(\"/renamed.html\")\n",
                    "  b\n",
                    "  [AFTER:#document.url()|#document.source()|#if document.body() != none { plain-text(document.body()).trim() }]\n",
                    "}\n",
                ),
            ),
            (
                "content/blog/parent.typ",
                concat!(
                    "#set document(output: (h, e, s) => \"/cbdir/\" + s + \".\" + e)\n",
                    "#document(output: \"child.html\")[Anchored child]\n",
                ),
            ),
        ]);
        let main = doc_html(&outputs_clone, "index.html");
        assert!(
            main.contains("INSIDE:https://example.com/|/content/main.typ"),
            "cloned body with #set document(output: ...) clobbered current page:\n{main}"
        );
        assert!(
            main.contains("AFTER:https://example.com/|/content/main.typ|Main prose."),
            "after cloned body, current page introspection broke:\n{main}"
        );
        let renamed = doc_html(&outputs_clone, "renamed.html");
        assert!(
            renamed.contains("INSIDE:https://example.com/renamed.html|/content/other.typ"),
            "renamed page itself failed current-page introspection:\n{renamed}"
        );
        assert!(
            doc_html(&outputs_clone, "cbdir/child.html").contains("Anchored child"),
            "relative inline child did not anchor under callback-derived parent output"
        );
    }

    /// `TwylaIntrospector` serves per-document metadata via `document_meta_key`
    /// without touching `DOCUMENTS_LIST_KEY`, resolves Pass-1 fallback values
    /// when `inner` is `EmptyIntrospector`, isolates comemo constraints from
    /// unrelated pages, preserves file-over-inline precedence, and caches the
    /// `DOCUMENTS_LIST_KEY` array in its `OnceLock`.
    #[test]
    fn introspector_per_document_meta_isolation_and_list_caching() {
        use typst::introspection::Introspect as _;

        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        std::fs::write(dir.path().join("content/main.typ"), "hi").unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let world = RenderWorld::new(&ctx).unwrap();

        let make_doc = |output: &str, title: &str| ResolvedDocument {
            output: output.to_string(),
            title: Some(typst::text::TextElem::packed(title)),
            date: None,
            description: None,
            kind: EcoString::from("page"),
            extra: Value::None,
            draft: false,
            redirect: None,
            redirect_status: RedirectStatus(302),
            body: typst::text::TextElem::packed(format!("body-{title}")),
            source: None,
            span: DeclSpan(Span::detached()),
        };

        let build_intro = |file_list: &[ResolvedDocument], inline_list: &[ResolvedDocument]| {
            let mut file_docs = Vec::new();
            let mut file_meta = HashMap::new();
            let mut file_bodies = HashMap::new();
            for doc in file_list {
                let dict = doc.to_dict(&ctx).into_value();
                file_meta
                    .entry(document_meta_key(&doc.output))
                    .or_insert_with(|| dict.clone());
                file_bodies
                    .entry(document_body_key(&doc.output))
                    .or_insert_with(|| doc.body.clone());
                file_docs.push(dict);
            }
            let mut inline_map = IdHashMap::new();
            for doc in inline_list {
                inline_map.insert_overwrite(Arc::new(doc.clone()));
            }
            TwylaIntrospector::new(
                Arc::new(EmptyIntrospector),
                IdHashMap::new(),
                &inline_map,
                Arc::new(file_docs),
                Arc::new(file_meta),
                Arc::new(file_bodies),
                &ctx,
            )
        };

        let inline_a = make_doc("inline-a.html", "IA1");
        let intro_v1 = build_intro(
            &[
                make_doc("page-a/index.html", "A1"),
                make_doc("page-b/index.html", "B1"),
            ],
            std::slice::from_ref(&inline_a),
        );
        // Unrelated file page changed + new inline page added; `page-a` and `inline-a` unchanged.
        let intro_v2 = build_intro(
            &[
                make_doc("page-a/index.html", "A1"),
                make_doc("page-b/index.html", "B2"),
            ],
            &[inline_a.clone(), make_doc("inline-b.html", "IB1")],
        );
        // `page-a` and `inline-a` themselves changed.
        let intro_v3 = build_intro(
            &[
                make_doc("page-a/index.html", "A2"),
                make_doc("page-b/index.html", "B1"),
            ],
            &[make_doc("inline-a.html", "IA2")],
        );

        let library = world.library();
        let traced = Traced::default();
        let mut sink = Sink::new();
        let empty = EmptyIntrospector;
        let mut engine = Engine {
            library,
            world: (&world as &dyn World).track(),
            introspector: Protected::new(empty.track()),
            traced: traced.track(),
            sink: sink.track_mut(),
            route: Route::default(),
        };
        let loc = Locator::root()
            .split()
            .next_location(&mut engine, 1, Span::detached());

        // 1. Pass-1 fallback (`inner = EmptyIntrospector`): `DocumentAtIntrospect`
        //    and `DocumentBodyAtIntrospect` return real values immediately and
        //    depend only on `document_meta_key` / `document_body_key` (not `DOCUMENTS_LIST_KEY`).
        let constraint_file = comemo::Constraint::new();
        let dict_a = DocumentAtIntrospect {
            location: loc,
            fallback_output: Some("page-a/index.html".into()),
        }
        .introspect(
            &mut engine,
            (&intro_v1 as &dyn Introspector).track_with(&constraint_file),
        );
        assert_eq!(
            dict_a.get("url").unwrap(),
            &Value::Str(Str::from("https://example.com/page-a/"))
        );
        let body_a = DocumentBodyAtIntrospect {
            location: loc,
            fallback_output: Some("page-a/index.html".into()),
        }
        .introspect(&mut engine, (&intro_v1 as &dyn Introspector).track());
        assert_eq!(body_a, Some(typst::text::TextElem::packed("body-A1")));
        // Without `fallback_output` (harvest_metadata), both stay pending/none.
        assert!(
            DocumentAtIntrospect {
                location: loc,
                fallback_output: None,
            }
            .introspect(&mut engine, (&intro_v1 as &dyn Introspector).track())
            .is_empty()
        );
        assert!(
            DocumentBodyAtIntrospect {
                location: loc,
                fallback_output: None,
            }
            .introspect(&mut engine, (&intro_v1 as &dyn Introspector).track())
            .is_none()
        );
        assert!(
            intro_v1.documents_list.get().is_none(),
            "DocumentAtIntrospect should not initialize DOCUMENTS_LIST_KEY"
        );
        assert!(
            constraint_file.validate(&intro_v2 as &dyn Introspector),
            "changing unrelated pages should not invalidate DocumentAtIntrospect"
        );
        assert!(
            !constraint_file.validate(&intro_v3 as &dyn Introspector),
            "changing the target page should invalidate DocumentAtIntrospect"
        );

        // 2. `ResolvedDocumentIntrospect` depends only on `document_meta_key("inline-a.html")`.
        let constraint_inline = comemo::Constraint::new();
        let dict_ia = ResolvedDocumentIntrospect(inline_a.clone()).introspect(
            &mut engine,
            (&intro_v1 as &dyn Introspector).track_with(&constraint_inline),
        );
        assert_eq!(
            dict_ia.get("url").unwrap(),
            &Value::Str(Str::from("https://example.com/inline-a.html"))
        );
        assert!(
            intro_v1.documents_list.get().is_none(),
            "ResolvedDocumentIntrospect should not initialize DOCUMENTS_LIST_KEY"
        );
        assert!(
            constraint_inline.validate(&intro_v2 as &dyn Introspector),
            "changing unrelated pages should not invalidate ResolvedDocumentIntrospect"
        );
        assert!(
            !constraint_inline.validate(&intro_v3 as &dyn Introspector),
            "changing the target inline page should invalidate ResolvedDocumentIntrospect"
        );

        // 3. File pages take precedence over inline pages on key collision.
        let intro_prec = build_intro(
            &[make_doc("same.html", "FromFile")],
            &[make_doc("same.html", "FromInline")],
        );
        let Some(Value::Dict(prec_dict)) = intro_prec.value(document_meta_key("same.html")) else {
            panic!("expected dict from file_meta");
        };
        assert_eq!(
            prec_dict.get("title").unwrap(),
            &Value::Content(typst::text::TextElem::packed("FromFile"))
        );

        // 4. `DOCUMENTS_LIST_KEY` caches the built array in `OnceLock` and invalidates on list changes.
        let constraint_list = comemo::Constraint::new();
        let list_a = DocumentsArrayIntrospect.introspect(
            &mut engine,
            (&intro_v1 as &dyn Introspector).track_with(&constraint_list),
        );
        assert!(intro_v1.documents_list.get().is_some());
        let Some(Value::Array(list_b)) = intro_v1.value(DOCUMENTS_LIST_KEY) else {
            panic!("expected cached Value::Array");
        };
        assert_eq!(list_a.len(), 3);
        assert!(
            std::ptr::eq(list_a.as_slice().as_ptr(), list_b.as_slice().as_ptr()),
            "DOCUMENTS_LIST_KEY should share the cached Array buffer across calls"
        );
        assert!(
            !constraint_list.validate(&intro_v2 as &dyn Introspector),
            "documents() constraint must invalidate when any page changes"
        );
    }

    /// Inline document discovery convergence, duplicate output conflict error,
    /// and `documents()` ordering/contents remain intact.
    #[test]
    fn inline_convergence_duplicate_conflict_and_documents_ordering() {
        let (compiled, outputs) = compile_raw_project(&[
            ("content/a.typ", "#set document(title: \"Page A\")\nA"),
            (
                "content/main.typ",
                concat!(
                    "#set document(title: \"Home\")\n",
                    "#document(output: \"extra.html\", title: \"Extra\")[Extra body]\n",
                    "#context [\n",
                    "  LIST:#for d in documents() [#(d.output + \":\" + plain-text(d.title) + \";\")]\n",
                    "]\n",
                ),
            ),
        ]);
        assert_eq!(compiled.iterations, 2);
        let main = doc_html(&outputs, "index.html");
        // File pages appear before discovered inline documents.
        let idx_a = main.find("/a/index.html:Page A;").expect("Page A in documents()");
        let idx_home = main.find("/index.html:Home;").expect("Home in documents()");
        let idx_extra = main.find("/extra.html:Extra;").expect("Extra in documents()");
        assert!(
            idx_a < idx_extra && idx_home < idx_extra,
            "file pages should precede inline documents in documents():\n{main}"
        );

        let conflict = compile_main_err(concat!(
            "#document(output: \"dup.html\")[First]\n",
            "#document(output: \"dup.html\")[Second]\n",
        ));
        assert!(
            conflict.contains("two different documents target the output `dup.html`"),
            "unexpected duplicate conflict diagnostic:\n{conflict}"
        );
    }

    /// Transient duplicate-output conflicts on Pass 1 (e.g. two inline pages
    /// emitted when `document.body() != none` whose output names derive from
    /// two distinct pending asset URLs) must be deferred until introspection
    /// stabilizes so the next pass resolves both to distinct paths cleanly.
    #[test]
    fn transient_output_conflict_from_pending_asset_urls_converges() {
        let (_, outputs) = compile_raw_project(&[(
            "content/main.typ",
            concat!(
                "Host prose.\n",
                "#context {\n",
                "  let u1 = asset.raw(\"alpha\", extension: \"txt\").url()\n",
                "  let u2 = asset.raw(\"beta\", extension: \"txt\").url()\n",
                "  let b = document.body()\n",
                "  if b != none {\n",
                "    let stem = u => u.split(\"/\").last().trim(\".txt\")\n",
                "    let d1 = document(output: \"derived/\" + stem(u1) + \".html\")[Page One: #u1]\n",
                "    let d2 = document(output: \"derived/\" + stem(u2) + \".html\")[Page Two: #u2]\n",
                "    [D1:#d1.url()|D2:#d2.url()]\n",
                "  }\n",
                "}\n",
            ),
        )]);

        let derived_docs: Vec<_> = outputs
            .docs()
            .filter(|d| d.output_path.starts_with("derived/"))
            .collect();
        assert_eq!(
            derived_docs.len(),
            2,
            "expected 2 distinct derived inline pages, got: {derived_docs:#?}"
        );
        assert!(
            derived_docs.iter().any(|d| d.html.contains("Page One:")),
            "missing Page One in derived docs"
        );
        assert!(
            derived_docs.iter().any(|d| d.html.contains("Page Two:")),
            "missing Page Two in derived docs"
        );
        for d in &derived_docs {
            assert!(
                !d.output_path.contains("__twyla-asset-pending__")
                    && !d.html.contains("__twyla-asset-pending__"),
                "pending placeholder leaked into derived doc {}:\n{}",
                d.output_path,
                d.html
            );
        }
        let main = doc_html(&outputs, "index.html");
        assert!(
            main.contains("D1:https://example.com/derived/")
                && main.contains("|D2:https://example.com/derived/")
                && !main.contains("__twyla-asset-pending__")
                && !main.contains("__twyla-doc-pending__"),
            "host links did not converge cleanly:\n{main}"
        );
    }
}
