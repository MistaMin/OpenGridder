#import <Cocoa/Cocoa.h>
#include "bridge.h"
#include "editor.h"
#include "opengridder.h"
#import "OpenGridderEditorView.h"
#include <cmath>
#include <cstdio>
#include <cstdlib>
extern "C" { void* ag_insert_create(); bool ag_insert_prepare(void*,double,uint32_t,uint32_t); bool ag_insert_process(void*,const float* const*,float* const*,uint32_t,uint32_t,bool); }
static void feed(void* p, float amp) {
    static long n = 0; float in[512], l[512], r[512];
    for (int b = 0; b < 188; ++b) { for (int i = 0; i < 512; ++i) in[i] = amp * std::sin(2 * M_PI * (++n) / 48.0);
        const float* ins[2] = {in, in}; float* outs[2] = {l, r}; ag_insert_process(p, ins, outs, 2, 512, false); }
}
@interface OpenGridderEditorView (Harness)
- (void)updateMeters;
@end
static OpenGridderEditorView* find(NSView* v) { if ([v isKindOfClass:[OpenGridderEditorView class]]) return (OpenGridderEditorView*)v;
    for (NSView* c in v.subviews) if (auto* f = find(c)) return f; return nil; }
static void shot(NSView* v, NSString* path) { [v display]; NSBitmapImageRep* rep = [v bitmapImageRepForCachingDisplayInRect:v.bounds];
    [v cacheDisplayInRect:v.bounds toBitmapImageRep:rep]; [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:path atomically:YES]; }
int main(int argc, char** argv) { @autoreleasepool {
    [NSApplication sharedApplication];
    NSString* out = @(argv[1]);
    void* p = ag_insert_create(); ag_insert_prepare(p, 48000, 512, 2);
    NSWindow* w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,864,420) styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    void* handle = ag_editor_create(p, nullptr, nullptr, nullptr);
    ag_editor_attach(handle, (__bridge void*)w.contentView);
    OpenGridderEditorView* v = find(w.contentView);
    printf("view %gx%g flipped %d\n", v.bounds.size.width, v.bounds.size.height, v.isFlipped);
    [v updateMeters]; feed(p, std::pow(10.0f, -18.0f / 20)); [v updateMeters]; shot(v, [out stringByAppendingString:@"/editor-vu.png"]);
    [v setIsVuMeterMode:NO]; [v updateMeters]; shot(v, [out stringByAppendingString:@"/editor-ppm.png"]); [v setIsVuMeterMode:YES];
    for (int k = 2; k + 1 < argc; k += 2) {           // click view points given as x y
        NSPoint at = [v convertPoint:NSMakePoint(atof(argv[k]), atof(argv[k+1])) toView:nil];
        for (int rep = 0; rep < 3; ++rep) {
            NSEvent* e = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:at modifierFlags:0 timestamp:0 windowNumber:w.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
            [v mouseDown:e]; feed(p, 0.1f); [v updateMeters];
            printf("click %s,%s -> character %.2f quality %.2f slot14 %.2f slot15 %.2f\n", argv[k], argv[k+1], ag_insert_get(p,7), ag_insert_get(p,8), ag_insert_get(p,23), ag_insert_get(p,24));
            shot(v, [NSString stringWithFormat:@"%@/editor-click-%d-%d.png", out, k / 2, rep]);
        }
    }
    ag_editor_release(handle); return 0; } }
