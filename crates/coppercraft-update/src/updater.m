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

@protocol CopperCraftUpdateItem
- (NSString *)displayVersionString;
@end

// The numbers of `mac::status` in lib.rs.
typedef enum { Unchecked, Checking, Current, Ready, Offered, Failed } State;

@interface CopperCraftUpdateDelegate : NSObject
@property(copy) NSString *feed;
@property(copy) NSString *askedFeed;
@property BOOL checked;
@property State state;
// The version of a Ready or Offered update, or why the check Failed.
@property(copy) NSString *text;
@property(copy) NSString *found;
@property(copy) NSDate *lastCheck;
@property(copy) void (^install)(void);
@end

// Sparkle says only that something went wrong; what the system said is underneath.
static NSString *reason(NSError *error) {
    for (NSError *e = error; e; e = e.userInfo[NSUnderlyingErrorKey]) {
        if ([e.domain isEqualToString:NSURLErrorDomain]) {
            return @"no connection";
        }
    }
    return error.localizedDescription;
}

@implementation CopperCraftUpdateDelegate
- (NSString *)feedURLStringForUpdater:(id)updater {
    self.askedFeed = self.feed;
    return self.feed;
}

- (BOOL)updater:(id)updater mayPerformUpdateCheck:(NSInteger)check error:(NSError **)error {
    self.checked = YES;
    self.found = nil;
    if (!self.install) {
        self.state = Checking;
    }
    return YES;
}

- (void)updater:(id)updater didFindValidUpdate:(id<CopperCraftUpdateItem>)item {
    self.found = item.displayVersionString;
}

- (void)updater:(id<CopperCraftUpdater>)updater didFinishUpdateCycleForUpdateCheck:(NSInteger)check error:(NSError *)error {
    BOOL newest = [error.domain isEqualToString:@"SUSparkleErrorDomain"] && error.code == 1001; // SUNoUpdateError
    if (!error || newest) {
        self.lastCheck = NSDate.date;
    }
    if (self.install) {
        return;
    }
    if (error && !newest) {
        self.state = Failed;
        self.text = reason(error);
    } else {
        self.state = self.found && !newest ? Offered : Current;
        self.text = self.found;
    }
    // The channel was changed while this check ran.
    if (![self.askedFeed ?: self.feed isEqualToString:self.feed]) {
        dispatch_async(dispatch_get_main_queue(), ^{
            [updater checkForUpdatesInBackground];
        });
    }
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
    willInstallUpdateOnQuit:(id<CopperCraftUpdateItem>)item
    immediateInstallationBlock:(void (^)(void))installHandler {
    // Leave automatic updates staged until normal quit. An explicit restart sends
    // a normal Apple quit event, which CopperCraft already handles with its
    // save-or-cancel prompt.
    self.install = installHandler;
    self.state = Ready;
    self.text = item.displayVersionString;
    self.lastCheck = NSDate.date;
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

// Look at the feed again without a window, unless a check is running: that one notices a new feed itself.
void coppercraft_update_look(void) {
    if ([NSThread isMainThread] && delegate.state != Checking && !delegate.install) {
        [[controller updater] checkForUpdatesInBackground];
    }
}

int coppercraft_update_state(double *checked, char *text, size_t size) {
    if (![NSThread isMainThread] || !delegate) {
        return Unchecked;
    }
    *checked = delegate.lastCheck.timeIntervalSince1970;
    strlcpy(text, delegate.text.UTF8String ?: "", size);
    return delegate.state;
}

// Asks this app to quit, then installs the waiting update and opens the new version.
bool coppercraft_update_restart(void) {
    if (![NSThread isMainThread] || !delegate.install) {
        return false;
    }
    delegate.install();
    return true;
}
