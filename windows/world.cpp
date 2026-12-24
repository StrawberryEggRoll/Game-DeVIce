// Windows adapter for the handheld geometry and grip. VISE owns the script
// tick, native calls and skeleton hook. Keep all SEH boundaries on this side.
#define NOMINMAX
#include <windows.h>
#include <atomic>
#include <cstdio>
#include <cstring>
#include "vise.h"
#include "streamed.hpp"

using Host = const vise_host_api_v1*;
using Word = uintptr_t;
static int native(Host h, uint64_t hash, const uint64_t* args, size_t n, uint64_t* out, size_t ret) {
    if (n > VISE_NATIVE_MAX_ARGS || ret > VISE_NATIVE_MAX_RETURNS) return 0;
    vise_native_ctx_v1 call{};
    call.size=sizeof(call);
    call.arg_count=uint32_t(n);
    if(n) std::memcpy(call.args,args,n*8);
    if (h->invoke_native(h->ctx,hash,&call)!=VISE_OK) return 0;
    std::memcpy(out,call.returns,ret*8);
    return 1;
}
static int copy(Word dst, Word src, size_t bytes) {
    __try { std::memcpy(reinterpret_cast<void*>(dst), reinterpret_cast<const void*>(src), bytes); return 1; }
    __except(EXCEPTION_EXECUTE_HANDLER) { return 0; }
}
static int routine(Word at, const uint64_t* args, size_t count, uint64_t* out) {
    __try {
        if(count==1) *out=reinterpret_cast<Word(*)(Word)>(at)(args[0]);
        else if(count==3) *out=reinterpret_cast<Word(*)(Word,Word,Word)>(at)(args[0],args[1],args[2]);
        else return 0;
        return 1;
    } __except(EXCEPTION_EXECUTE_HANDLER) {return 0;}
}
static int guarded(void(*run)(void*),void* data) {
    __try {run(data); return 1;}
    __except(GetExceptionCode()==EXCEPTION_ACCESS_VIOLATION ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {return 0;}
}
static void log_line(Host h, int warn, const char* line, size_t n) {
    if(h->log) h->log(h->ctx, warn ? VISE_LOG_WARN : VISE_LOG_INFO, {line,n});
}
static uint64_t install(Host h, Word rva, const uint8_t* expected, size_t n, Word callback, Word* original) {
    if(!h->register_hook || !h->unregister_hook) return 0;
    vise_hook_desc_v1 desc{};
    desc.size=sizeof(desc);
    desc.target_rva=rva;
    desc.detour=reinterpret_cast<void*>(callback);
    desc.original=reinterpret_cast<void**>(original);
    desc.expected=expected;
    desc.expected_len=uint32_t(n);
    vise_handle_t handle{};
    if(h->register_hook(h->ctx,&desc,&handle)!=VISE_OK || !handle.id) return 0;
    return handle.id | (uint64_t(handle.generation)<<32);
}
static int remove_hook(Host h,uint64_t id) {
    return h->unregister_hook(h->ctx, {uint32_t(id),uint32_t(id>>32)})!=VISE_ERR_UNAVAILABLE;
}

static int sync_geometry(Word base, Word cpu, size_t len, int upload) {
    return gd_streamed::sync(base, cpu, len, upload != 0);
}
struct World {
    Host api;
    Word base, size;
    decltype(&native) invoke;
    decltype(&copy) transfer;
    decltype(&routine) game_call;
    decltype(&guarded) pose;
    decltype(&log_line) log;
    decltype(&install) hook;
    decltype(&remove_hook) unhook;
    decltype(&sync_geometry) sync;
};
extern "C" void gd_world_tick(const World*,uint64_t,uint64_t);
extern "C" void gd_world(Host api,uint64_t lo,uint64_t hi) {
    static std::atomic<bool> warned{false};
    static thread_local const char *last_status = nullptr;
    if(!lo && !hi) {
        warned.store(false);
        last_status = nullptr;
        gd_world_tick(nullptr,0,0);
        return;
    }
    vise_target_image_info_v1 t{};
    t.size=sizeof(t);
    const bool known=api && api->target_image && api->target_image(api->ctx,&t)==VISE_OK;
    if(!known || !api->invoke_native ||
        !t.build.data || t.build.len!=7 || std::memcmp(t.build.data,"1.0.2.1",7) ||
        !t.base_address || t.image_size!=184995840 || t.coff_timestamp!=0x6AF783D4) {
        gd_world_tick(nullptr,0,0);
        if(api && !warned.exchange(true)) {
            char line[192];
            if(!known || !api->invoke_native) {
                std::snprintf(line,sizeof line,
                    "[GameDevice] handset view disabled, VISE %s unavailable",
                    !known ? "target image" : "native calls");
            } else {
                std::snprintf(line,sizeof line,
                    "[GameDevice] handset view requires verified build 1.0.2.1, image size %llu, timestamp 0x%08X",
                    static_cast<unsigned long long>(t.image_size),static_cast<unsigned>(t.coff_timestamp));
            }
            log_line(api,1,line,std::strlen(line));
        }
        return;
    }
    const World h{api,t.base_address,t.image_size,native,copy,routine,guarded,log_line,install,remove_hook,sync_geometry};
    const auto previous = gd_streamed::status();
    gd_world_tick(&h,lo,hi);
    const auto status = gd_streamed::status();
    if (status != previous && status != last_status) {
        char line[180];
        std::snprintf(line,sizeof line,"[GameDevice] Geometry upload check returned %s", status);
        log_line(api,0,line,std::strlen(line));
        last_status = status;
    }
}
