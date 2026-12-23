// Stands in for the app in scripts/ci/test_mac_update.py: the real updater bridge without a window.
//   stand-in <feed address> <seconds to run>
#import <AppKit/AppKit.h>

bool coppercraft_update_start(const char *feed);

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        app.activationPolicy = NSApplicationActivationPolicyProhibited;
        const char *feed = argv[1];
        dispatch_async(dispatch_get_main_queue(), ^{
            printf("started %d\n", coppercraft_update_start(feed));
        });
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, atoi(argv[2]) * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            NSUInteger windows = 0;
            for (NSWindow *w in app.windows) windows += w.visible;
            printf("windows %lu\n", windows);
            fflush(stdout);
            [app terminate:nil];
        });
        [app run];
    }
}
