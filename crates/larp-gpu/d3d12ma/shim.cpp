// The layer's use of D3D12 Memory Allocator (D3D12MemAlloc.h, D3D12MemAlloc.cpp: AMD's, v3.3.0, as
// released; LICENSE.txt, NOTICES.txt), as C functions for `larp_gpu::texheap`.
//
// A texture is placed in a piece of a heap of one of three pools of the allocator's: by what the heap
// may hold (textures that are targets, and those that are not: as the lowest heap tier wants them),
// and the textures placed on 4 KiB apart from the others (below).
// The pools have a fixed heap size. That is what keeps the allocator's own budget rule out: in its
// default pools, and in a pool that sizes its heaps itself, an allocation made while the process is
// over the system's budget gets a heap of its own before the heaps there are looked at
// (`CalcAllocationParams`, `AllocateMemory`), so their free space is never taken again and every
// texture is a heap. A pool with a fixed heap size has no such path. Whether a pool may make a heap
// is the caller's word (`grow`).
//
// A small texture is placed on 4 KiB where the host allows it (`on_4k`): at the default alignment
// every texture takes a multiple of 64 KiB, and most streamed textures are smaller than that. The
// allocator asks for it only on its own `CreateResource` path, which would own the texture; here
// the caller's `AllocateMemory` is given the sizes the device answers. These textures have heaps of
// their own: tens of thousands of pieces of a few KiB, taken and given back among pieces of
// megabytes, leave free space in which no large texture fits, and a heap is then made for one with
// hundreds of megabytes free (a drive as a Series S: 12 heaps made so with 600 to 870 MB free).
//
// The piece is the texture's private data, so it goes back to the allocator when the host destroys
// the texture, whoever held it last.
#include "D3D12MemAlloc.h"

#include <atomic>
#include <mutex>
#include <new>
#include <unordered_map>

// {5C2E8E1B-93F4-4B0C-A6D1-3E7F0B2A9C44}
static const GUID PIECE = { 0x5c2e8e1b, 0x93f4, 0x4b0c, { 0xa6, 0xd1, 0x3e, 0x7f, 0x0b, 0x2a, 0x9c, 0x44 } };
// {7A1D2F60-4C8B-4E3A-9F5D-6B8C1E0A2D73}
static const GUID PIECE_SELF = { 0x7a1d2f60, 0x4c8b, 0x4e3a, { 0x9f, 0x5d, 0x6b, 0x8c, 0x1e, 0x0a, 0x2d, 0x73 } };

// After GIMZZY's guide fixes, each off unless the layer sets it (`larp_gpu::texheap`):
// `LARP_TEXHEAP_PACK=1` best fit (`STRATEGY_MIN_MEMORY`) in the pools; `LARP_KEPT_BY_HEAP=1` the bytes
// each heap's pieces take, for the kept textures' choice of which heap to empty (`larp_gpu::mips`).
static std::atomic<int> g_pack{0};
static std::atomic<int> g_track{0};
// After LarpCeption (f23fa82, from NoxVI; GPL-3.0), each off unless the layer sets it
// (`LARP_TEXHEAP_FAST`, `larp_gpu::texheap`): `g_cache` the device's sizes of a description kept per
// thread (`requirements`); the late budget check is `larp_d3d12ma_texture_late`'s.
static std::atomic<int> g_cache{0};
static std::mutex g_used_mutex;
static std::unordered_map<ID3D12Heap*, UINT64> g_used;

// With `g_track`: a texture's piece and the bytes of its heap it takes, as the texture's private data
// in place of the allocation, so both go back when the host destroys the texture.
class Piece final : public IUnknown {
public:
    Piece(D3D12MA::Allocation* allocation, ID3D12Heap* heap, UINT64 bytes) : allocation_(allocation), heap_(heap), bytes_(bytes) {
        if (heap_) {
            std::lock_guard<std::mutex> lock(g_used_mutex);
            g_used[heap_] += bytes_;
        }
    }
    ~Piece() {
        if (heap_) {
            std::lock_guard<std::mutex> lock(g_used_mutex);
            auto it = g_used.find(heap_);
            if (it != g_used.end()) {
                if (it->second <= bytes_) g_used.erase(it);
                else it->second -= bytes_;
            }
        }
        allocation_->Release();
    }
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        if (IsEqualIID(iid, IID_IUnknown) || IsEqualIID(iid, PIECE_SELF)) {
            *out = static_cast<IUnknown*>(this);
            AddRef();
            return S_OK;
        }
        *out = nullptr;
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs_; }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG refs = --refs_;
        if (!refs) delete this;
        return refs;
    }
    ID3D12Heap* heap() const { return heap_; }

private:
    std::atomic<ULONG> refs_{1};
    D3D12MA::Allocation* allocation_;
    ID3D12Heap* heap_;
    UINT64 bytes_;
};

struct Heaps {
    D3D12MA::Allocator* allocator;
    // [0] textures that are no targets, [1] targets, [2] textures placed on 4 KiB (no targets).
    D3D12MA::Pool* pools[3];
    UINT64 block;
};

static D3D12_HEAP_FLAGS holds(int target) {
    return target ? D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES : D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES;
}

// The allocator and its pools of heaps of `block` bytes.
extern "C" HRESULT larp_d3d12ma_create(ID3D12Device* device, IDXGIAdapter* adapter, UINT64 block, Heaps** heaps) {
    *heaps = nullptr;
    D3D12MA::ALLOCATOR_DESC desc = {};
    desc.pDevice = device;
    desc.pAdapter = adapter;
    // A heap is not zeroed at its making: a piece holds what the texture before it held anyway.
    desc.Flags = D3D12MA::ALLOCATOR_FLAG_DEFAULT_POOLS_NOT_ZEROED;
    Heaps made = {};
    made.block = block;
    HRESULT hr = D3D12MA::CreateAllocator(&desc, &made.allocator);
    for (int i = 0; SUCCEEDED(hr) && i < 3; ++i) {
        D3D12MA::POOL_DESC pool = {};
        pool.HeapProperties.Type = D3D12_HEAP_TYPE_DEFAULT;
        pool.HeapFlags = holds(i == 1) | D3D12MA_RECOMMENDED_HEAP_FLAGS;
        pool.BlockSize = block;
        hr = made.allocator->CreatePool(&pool, &made.pools[i]);
    }
    if (FAILED(hr)) {
        for (D3D12MA::Pool* pool : made.pools)
            if (pool) pool->Release();
        if (made.allocator) made.allocator->Release();
        return hr;
    }
    *heaps = new Heaps(made);
    return S_OK;
}

// The most a texture takes at the default alignment for the small alignment to be asked for it.
// The host allows 4 KiB for a texture whose most detailed level is 64 KiB at most, and such a
// texture with all its levels takes under 128 KiB; the device says whether one asked is allowed.
static const UINT64 SMALL_MOST = 128 << 10;

// What `desc` takes placed on 4 KiB, where that is allowed and is less than `whole` (what it takes
// at the default alignment): `desc` then names that alignment, as the placed texture's description
// must. Not for a target (the host allows those only the default) nor a texture of several samples.
// A host that cannot place on 4 KiB answers with the default alignment, with a size made larger so
// that it can align the texture itself (vkd3d-proton, where the driver wants more), or with no
// size: each leaves `desc` as it was.
static bool on_4k(ID3D12Device* device, D3D12_RESOURCE_DESC* desc, D3D12_RESOURCE_ALLOCATION_INFO* whole) {
    if (whole->SizeInBytes > SMALL_MOST || desc->Alignment != 0 || desc->SampleDesc.Count != 1 ||
        desc->Layout != D3D12_TEXTURE_LAYOUT_UNKNOWN || desc->Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ||
        (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)))
        return false;
    desc->Alignment = D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT;
    const D3D12_RESOURCE_ALLOCATION_INFO on = device->GetResourceAllocationInfo(0, 1, desc);
    if (on.SizeInBytes != UINT64_MAX && on.Alignment == D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT &&
        on.SizeInBytes < whole->SizeInBytes) {
        *whole = on;
        return true;
    }
    desc->Alignment = 0;
    return false;
}

// A texture of `desc` in `state`, placed in a piece of `info`'s size and alignment (what the device
// answered for `desc`) of a heap, of the pool of the textures on 4 KiB with `on_small`; `how` as
// `larp_d3d12ma_texture`'s, without the 4.
// With `late` (not null), `grow` is not used: the heaps there are are tried first, and only where none
// has room is `late` asked whether a heap may be made (`how` 1 where not: made all the same).
using LateGrow = int (*)(UINT64 bytes);
static HRESULT place(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* desc,
                     const D3D12_RESOURCE_ALLOCATION_INFO* info, bool on_small, D3D12_RESOURCE_STATES state, BOOL grow,
                     LateGrow late, ID3D12Resource** texture, UINT32* how) {
    *texture = nullptr;
    *how = 0;
    const int target = (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)) != 0;
    D3D12MA::Allocation* piece = nullptr;
    HRESULT hr;
    if (info->SizeInBytes > heaps->block) {
        D3D12MA::ALLOCATION_DESC own = {};
        own.HeapType = D3D12_HEAP_TYPE_DEFAULT;
        own.ExtraHeapFlags = holds(target);
        own.Flags = D3D12MA::ALLOCATION_FLAG_COMMITTED;
        hr = heaps->allocator->AllocateMemory(&own, info, &piece);
        *how = 2;
    } else {
        D3D12MA::ALLOCATION_DESC in = {};
        in.CustomPool = heaps->pools[on_small ? 2 : target];
        const D3D12MA::ALLOCATION_FLAGS pack = g_pack.load(std::memory_order_relaxed)
            ? D3D12MA::ALLOCATION_FLAG_STRATEGY_MIN_MEMORY
            : D3D12MA::ALLOCATION_FLAG_NONE;
        if (late) {
            in.Flags = pack | D3D12MA::ALLOCATION_FLAG_NEVER_ALLOCATE;
            hr = heaps->allocator->AllocateMemory(&in, info, &piece);
            if (FAILED(hr)) {
                // The allocator's lock is not held here.
                const int may = late(heaps->block);
                in.Flags = pack;
                hr = heaps->allocator->AllocateMemory(&in, info, &piece);
                *how = may ? 0 : 1;
            }
        } else {
        in.Flags = pack | (grow ? D3D12MA::ALLOCATION_FLAG_NONE : D3D12MA::ALLOCATION_FLAG_NEVER_ALLOCATE);
        hr = heaps->allocator->AllocateMemory(&in, info, &piece);
        if (FAILED(hr) && !grow) {
            in.Flags = pack;
            hr = heaps->allocator->AllocateMemory(&in, info, &piece);
            *how = 1;
        }
        }
    }
    if (FAILED(hr)) return hr;
    hr = device->CreatePlacedResource(piece->GetHeap(), piece->GetOffset(), desc, state, nullptr, IID_PPV_ARGS(texture));
    if (SUCCEEDED(hr) && g_track.load(std::memory_order_relaxed)) {
        Piece* held = new (std::nothrow) Piece(piece, *how == 2 ? nullptr : piece->GetHeap(), piece->GetSize());
        if (held) {
            hr = (*texture)->SetPrivateDataInterface(PIECE, held);
            // The texture holds the piece now (which holds the allocation); where it does not, this gives both back.
            held->Release();
            if (FAILED(hr)) {
                (*texture)->Release();
                *texture = nullptr;
            }
            return hr;
        }
    }
    if (SUCCEEDED(hr)) hr = (*texture)->SetPrivateDataInterface(PIECE, piece);
    // The texture holds the piece now; where it does not, this gives the piece back.
    piece->Release();
    if (FAILED(hr) && *texture) {
        (*texture)->Release();
        *texture = nullptr;
    }
    return hr;
}

// The sizes the device answers for a description (`whole`, and `on4k` placed on 4 KiB where
// `on_4k` allows it): they depend on the description alone. With `g_cache`, each thread keeps the
// last 128 descriptions' by hash, so a texture of a description seen before asks the device nothing.
struct Requirements {
    const Heaps* owner;
    D3D12_RESOURCE_DESC desc;
    D3D12_RESOURCE_ALLOCATION_INFO whole;
    D3D12_RESOURCE_ALLOCATION_INFO on4k;
    bool has_small;
};
static constexpr UINT32 REQUIREMENT_SLOTS = 128;
static thread_local Requirements requirements[REQUIREMENT_SLOTS] = {};

static bool same_description(const D3D12_RESOURCE_DESC& a, const D3D12_RESOURCE_DESC& b) {
    return a.Dimension == b.Dimension && a.Alignment == b.Alignment && a.Width == b.Width && a.Height == b.Height &&
           a.DepthOrArraySize == b.DepthOrArraySize && a.MipLevels == b.MipLevels && a.Format == b.Format &&
           a.SampleDesc.Count == b.SampleDesc.Count && a.SampleDesc.Quality == b.SampleDesc.Quality &&
           a.Layout == b.Layout && a.Flags == b.Flags;
}

// `desc`'s sizes, as `larp_d3d12ma_texture` asks them: `whole`, then `on_4k`'s (`has_small`).
static Requirements requirements_of(const Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC& desc) {
    Requirements* slot = nullptr;
    if (g_cache.load(std::memory_order_relaxed)) {
        const UINT64 fields[] = { static_cast<UINT64>(desc.Dimension), desc.Alignment, desc.Width, desc.Height,
                                  desc.DepthOrArraySize, desc.MipLevels, static_cast<UINT64>(desc.Format),
                                  desc.SampleDesc.Count, desc.SampleDesc.Quality, static_cast<UINT64>(desc.Layout),
                                  static_cast<UINT64>(desc.Flags) };
        UINT64 hash = 14695981039346656037ull;
        for (UINT64 value : fields) hash = (hash ^ value) * 1099511628211ull;
        slot = &requirements[(hash ^ (hash >> 32)) & (REQUIREMENT_SLOTS - 1)];
        if (slot->owner == heaps && same_description(slot->desc, desc)) return *slot;
    }
    Requirements made = {};
    made.owner = heaps;
    made.desc = desc;
    made.whole = device->GetResourceAllocationInfo(0, 1, &desc);
    if (made.whole.SizeInBytes != UINT64_MAX) {
        D3D12_RESOURCE_DESC small_desc = desc;
        made.on4k = made.whole;
        made.has_small = on_4k(device, &small_desc, &made.on4k);
        if (slot) *slot = made;
    }
    return made;
}

// A texture of `asked` in `state`, placed in a piece of a heap; `bytes` is the piece's size. With
// `grow` its pool may make a heap for it; without, it is placed in the heaps there are, and only
// where none has room is a heap made all the same (`how` 1: the texture is needed); with `late`, as
// `place` says. A texture larger than a heap gets a heap of its own (`how` 2). `how` has 4 added for
// a texture placed on 4 KiB, and `saved` is what that took less than the default alignment would
// have. A texture the device said it places on 4 KiB and then does not is placed at the default
// alignment.
static HRESULT texture_with(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* asked,
                            D3D12_RESOURCE_STATES state, BOOL grow, LateGrow late, ID3D12Resource** texture,
                            UINT64* bytes, UINT32* how, UINT64* saved) {
    *texture = nullptr;
    *how = 0;
    *saved = 0;
    D3D12_RESOURCE_DESC desc = *asked;
    const Requirements r = requirements_of(heaps, device, desc);
    if (r.whole.SizeInBytes == UINT64_MAX) return E_INVALIDARG;
    if (r.has_small) {
        desc.Alignment = D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT;
        *bytes = r.on4k.SizeInBytes;
        if (SUCCEEDED(place(heaps, device, &desc, &r.on4k, true, state, grow, late, texture, how))) {
            *how += 4;
            *saved = r.whole.SizeInBytes - r.on4k.SizeInBytes;
            return S_OK;
        }
        desc.Alignment = 0;
    }
    *bytes = r.whole.SizeInBytes;
    return place(heaps, device, &desc, &r.whole, false, state, grow, late, texture, how);
}

extern "C" HRESULT larp_d3d12ma_texture(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* asked,
                                           D3D12_RESOURCE_STATES state, BOOL grow, ID3D12Resource** texture,
                                           UINT64* bytes, UINT32* how, UINT64* saved) {
    return texture_with(heaps, device, asked, state, grow, nullptr, texture, bytes, how, saved);
}

// `larp_d3d12ma_texture` with the budget asked late (`LARP_TEXHEAP_FAST`): `late` is asked whether a
// heap may be made only where the heaps there are have no room.
extern "C" HRESULT larp_d3d12ma_texture_late(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* asked,
                                                D3D12_RESOURCE_STATES state, LateGrow late, ID3D12Resource** texture,
                                                UINT64* bytes, UINT32* how, UINT64* saved) {
    return texture_with(heaps, device, asked, state, TRUE, late, texture, bytes, how, saved);
}

// The heap a texture's piece is in (0: not known, as without `g_track`); `own` 1 for a texture with a
// heap of its own.
extern "C" UINT64 larp_d3d12ma_texture_heap(ID3D12Resource* texture, int* own) {
    *own = 0;
    IUnknown* data = nullptr;
    UINT size = sizeof(data);
    if (!texture || FAILED(texture->GetPrivateData(PIECE, &size, &data)) || !data) return 0;
    UINT64 at = 0;
    Piece* piece = nullptr;
    if (SUCCEEDED(data->QueryInterface(PIECE_SELF, reinterpret_cast<void**>(&piece)))) {
        at = reinterpret_cast<UINT64>(piece->heap());
        if (!at) *own = 1;
        piece->Release();
    }
    data->Release();
    return at;
}

// The bytes the pieces of `heap` take (with `g_track`).
extern "C" UINT64 larp_d3d12ma_heap_used(UINT64 heap) {
    std::lock_guard<std::mutex> lock(g_used_mutex);
    auto it = g_used.find(reinterpret_cast<ID3D12Heap*>(heap));
    return it == g_used.end() ? 0 : it->second;
}

extern "C" void larp_d3d12ma_set_modes(int pack, int track) {
    g_pack.store(pack != 0, std::memory_order_relaxed);
    g_track.store(track != 0, std::memory_order_relaxed);
}

extern "C" void larp_d3d12ma_set_cache(int cache) {
    g_cache.store(cache != 0, std::memory_order_relaxed);
}

// The bytes of the allocator's heaps of the card's own memory, and those of them in pieces taken (the
// allocator's own counts; no pass over its heaps).
extern "C" void larp_d3d12ma_bytes(Heaps* heaps, UINT64* all, UINT64* taken) {
    D3D12MA::Budget own = {};
    heaps->allocator->GetBudget(&own, nullptr);
    *all = own.Stats.BlockBytes;
    *taken = own.Stats.AllocationBytes;
}

// The pools' heaps: their count and bytes (a pass over them, for a line said now and then), and how
// many of them are empty and kept. What `larp_d3d12ma_bytes` counts beyond these bytes is in heaps
// of one texture.
extern "C" void larp_d3d12ma_blocks(Heaps* heaps, UINT64* count, UINT64* bytes, UINT64* spare) {
    *count = 0;
    *bytes = 0;
    *spare = 0;
    for (D3D12MA::Pool* pool : heaps->pools) {
        D3D12MA::Statistics s = {};
        pool->GetStatistics(&s);
        *count += s.BlockCount;
        *bytes += s.BlockBytes;
        *spare += pool->GetEmptyBlockCount();
    }
}

// How many empty heaps each pool keeps instead of giving them back to the driver (the number is
// `crate::cardmem`'s word); the empty heaps of a pool past `count` go back now. A heap given back
// the moment it empties had a late read of the title's land in its range.
extern "C" void larp_d3d12ma_spares(Heaps* heaps, UINT64 count) {
    for (D3D12MA::Pool* pool : heaps->pools) pool->SetSpareBlocks(static_cast<size_t>(count));
}
