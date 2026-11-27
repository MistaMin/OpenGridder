#pragma once
// A 100 ms main-queue timer that is safe to stop from any thread: stop() waits for a running
// tick, and no tick starts afterwards.
#include <dispatch/dispatch.h>
#include <mutex>

class AgTicker {
public:
    void start(void* owner, void (*tick)(void*)) {
        if (source_ != nullptr) return;
        state_ = new State{{}, owner, tick};
        source_ = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
        dispatch_set_context(source_, state_);
        dispatch_source_set_event_handler_f(source_, &AgTicker::run);
        dispatch_set_finalizer_f(source_, &AgTicker::destroy);   // after the last tick has returned
        dispatch_source_set_timer(source_, dispatch_time(DISPATCH_TIME_NOW, 100 * NSEC_PER_MSEC), 100 * NSEC_PER_MSEC, 20 * NSEC_PER_MSEC);
        dispatch_resume(source_);
    }
    void stop() {
        if (source_ == nullptr) return;
        {
            std::lock_guard<std::recursive_mutex> guard(state_->lock);
            state_->owner = nullptr;
        }
        dispatch_source_cancel(source_);
        dispatch_release(source_);
        source_ = nullptr;
        state_ = nullptr;
    }
    ~AgTicker() { stop(); }

private:
    struct State {
        std::recursive_mutex lock;
        void* owner;
        void (*tick)(void*);
    };
    static void run(void* context) {
        auto* state = static_cast<State*>(context);
        std::lock_guard<std::recursive_mutex> guard(state->lock);
        if (state->owner != nullptr) state->tick(state->owner);
    }
    static void destroy(void* context) { delete static_cast<State*>(context); }
    dispatch_source_t source_ = nullptr;
    State* state_ = nullptr;
};
