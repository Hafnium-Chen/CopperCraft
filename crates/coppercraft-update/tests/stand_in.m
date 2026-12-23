// Stands in for the app in scripts/ci/test_mac_update.py: the real updater bridge without a window.
//   stand-in <feed address> <seconds to run> [restart | <feed address to change to>]
// Without arguments, as an update opens it, it leaves the file "reopened" beside the app and ends.
#import <AppKit/AppKit.h>

bool coppercraft_update_start(const char *feed);
void coppercraft_update_look(void);
int coppercraft_update_state(double *checked, char *text, size_t size);
bool coppercraft_update_restart(void);

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        if (argc < 3) {
            NSURL *beside = [NSBundle.mainBundle.bundleURL URLByDeletingLastPathComponent];
            return ![NSData.data writeToURL:[beside URLByAppendingPathComponent:@"reopened"] atomically:YES];
        }
        NSApplication *app = NSApplication.sharedApplication;
        app.activationPolicy = NSApplicationActivationPolicyProhibited;
        const char *feed = argv[1];
        dispatch_async(dispatch_get_main_queue(), ^{
            printf("started %d\n", coppercraft_update_start(feed));
        });
        if (argc > 3 && !strncmp(argv[3], "http", 4)) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
                coppercraft_update_start(argv[3]);
                coppercraft_update_look();
            });
        }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, atoi(argv[2]) * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            NSUInteger windows = 0;
            for (NSWindow *w in app.windows) windows += w.visible;
            char text[512] = "";
            double checked = 0;
            int state = coppercraft_update_state(&checked, text, sizeof text);
            printf("windows %lu\nstate %d %d %s\n", windows, state, checked > 0, text);
            fflush(stdout);
            // Sparkle asks the app to quit; if it does not, the test sees no new version opened.
            if (argc > 3 && !strcmp(argv[3], "restart") && coppercraft_update_restart()) return;
            [app terminate:nil];
        });
        [app run];
    }
}
