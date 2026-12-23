#import <Foundation/Foundation.h>

// Sparkle is optional for local builds. Resolve its controller from the bundled
// framework so those builds need neither the framework nor its headers.
@protocol CopperCraftUpdater
- (void)checkForUpdatesInBackground;
@end

@protocol CopperCraftUpdaterController
- (instancetype)initWithStartingUpdater:(BOOL)start
                        updaterDelegate:(id)delegate
                     userDriverDelegate:(id)driverDelegate;
- (id<CopperCraftUpdater>)updater;
- (void)startUpdater;
- (void)checkForUpdates:(id)sender;
@end

@interface CopperCraftUpdateDelegate : NSObject
@property(copy) NSString *feed;
@property BOOL checked;
@end

@implementation CopperCraftUpdateDelegate
- (NSString *)feedURLStringForUpdater:(id)updater {
    return self.feed;
}

- (BOOL)updater:(id)updater mayPerformUpdateCheck:(NSInteger)check error:(NSError **)error {
    self.checked = YES;
    return YES;
}

// Sparkle waits out the rest of the hour since the last check, also over a restart. Check once at start.
- (void)updater:(id<CopperCraftUpdater>)updater willScheduleUpdateCheckAfterDelay:(NSTimeInterval)delay {
    if (!self.checked) {
        self.checked = YES;
        dispatch_async(dispatch_get_main_queue(), ^{
            [updater checkForUpdatesInBackground];
        });
    }
}

- (BOOL)updater:(id)updater
    willInstallUpdateOnQuit:(id)item
    immediateInstallationBlock:(void (^)(void))installHandler {
    // Leave automatic updates staged until normal quit. An explicit restart in
    // Sparkle's UI sends a normal Apple quit event, which CopperCraft already
    // handles with its save-or-cancel prompt.
    return YES;
}
@end

static id<CopperCraftUpdaterController> controller;
static CopperCraftUpdateDelegate *delegate;

// The feed is public: nothing here may send a key.
bool coppercraft_update_start(const char *feed) {
    if (![NSThread isMainThread] || !feed) {
        return false;
    }
    if (controller) {
        delegate.feed = @(feed);
        return true;
    }

    NSURL *frameworkURL = [NSBundle.mainBundle.privateFrameworksURL URLByAppendingPathComponent:@"Sparkle.framework"];
    if (![frameworkURL checkResourceIsReachableAndReturnError:nil]) {
        return false;
    }
    NSBundle *framework = [NSBundle bundleWithURL:frameworkURL];
    NSError *error = nil;
    if (![framework loadAndReturnError:&error]) {
        NSLog(@"CopperCraft could not load its updater: %@", error.localizedDescription);
        return false;
    }
    Class controllerClass = NSClassFromString(@"SPUStandardUpdaterController");
    delegate = [CopperCraftUpdateDelegate new];
    delegate.feed = @(feed);
    controller = [(id<CopperCraftUpdaterController>)[controllerClass alloc]
        initWithStartingUpdater:NO updaterDelegate:delegate userDriverDelegate:nil];
    [controller startUpdater];
    return controller != nil;
}

void coppercraft_update_check(void) {
    if ([NSThread isMainThread]) {
        [controller checkForUpdates:nil];
    }
}
