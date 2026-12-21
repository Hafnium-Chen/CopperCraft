#import <Foundation/Foundation.h>

// Sparkle is optional for local builds. Resolve its controller from the bundled
// framework so those builds need neither the framework nor its headers.
@protocol CopperCraftUpdater
@property(copy) NSDictionary<NSString *, NSString *> *httpHeaders;
@end

@protocol CopperCraftUpdaterController
- (instancetype)initWithStartingUpdater:(BOOL)start
                        updaterDelegate:(id)delegate
                     userDriverDelegate:(id)driverDelegate;
- (id<CopperCraftUpdater>)updater;
- (void)startUpdater;
- (void)checkForUpdates:(id)sender;
@end

static BOOL projectDirty;
static void (^pendingInstall)(void);

@interface CopperCraftUpdateDelegate : NSObject
@end

@implementation CopperCraftUpdateDelegate
- (NSString *)feedURLStringForUpdater:(id)updater {
    return [NSBundle.mainBundle objectForInfoDictionaryKey:@"SUFeedURL"];
}

- (void)updater:(id)updater willDownloadUpdate:(id)item withRequest:(NSMutableURLRequest *)request {
    NSURL *feed = [NSURL URLWithString:[self feedURLStringForUpdater:updater]];
    NSURL *download = request.URL;
    if (![download.scheme isEqualToString:@"https"] ||
        ![download.host isEqualToString:feed.host] ||
        (download.port ?: @443).integerValue != (feed.port ?: @443).integerValue) {
        [request setValue:nil forHTTPHeaderField:@"Authorization"];
    }
}

- (BOOL)updater:(id)updater
    shouldPostponeRelaunchForUpdate:(id)item
    untilInvokingBlock:(void (^)(void))installHandler {
    if (!projectDirty) {
        return NO;
    }
    pendingInstall = [installHandler copy];
    return YES;
}
@end

static id<CopperCraftUpdaterController> controller;
static CopperCraftUpdateDelegate *delegate;

bool coppercraft_update_start(void) {
    if (![NSThread isMainThread]) {
        return false;
    }
    if (controller) {
        return true;
    }

    NSBundle *main = NSBundle.mainBundle;
    NSString *feed = [main objectForInfoDictionaryKey:@"SUFeedURL"];
    if (![feed hasPrefix:@"https://"] || !main.privateFrameworksURL) {
        return false;
    }
    NSURL *frameworkURL = [main.privateFrameworksURL URLByAppendingPathComponent:@"Sparkle.framework"];
    NSBundle *framework = [NSBundle bundleWithURL:frameworkURL];
    NSError *error = nil;
    if (![framework loadAndReturnError:&error]) {
        NSLog(@"CopperCraft could not load its updater: %@", error.localizedDescription);
        return false;
    }
    Class controllerClass = NSClassFromString(@"SPUStandardUpdaterController");
    delegate = [CopperCraftUpdateDelegate new];
    controller = [(id<CopperCraftUpdaterController>)[controllerClass alloc]
        initWithStartingUpdater:NO updaterDelegate:delegate userDriverDelegate:nil];
    if (!controller) {
        return false;
    }
    NSURL *tokenURL = [main URLForResource:@"BetaFeedToken" withExtension:nil];
    if (tokenURL) {
        NSString *token = [NSString stringWithContentsOfURL:tokenURL encoding:NSUTF8StringEncoding error:nil];
        if (token.length) {
            controller.updater.httpHeaders = @{@"Authorization": [@"token " stringByAppendingString:token]};
        }
    }
    [controller startUpdater];
    return true;
}

void coppercraft_update_check(void) {
    if ([NSThread isMainThread]) {
        [controller checkForUpdates:nil];
    }
}

void coppercraft_update_set_dirty(bool dirty) {
    if (![NSThread isMainThread]) {
        return;
    }
    projectDirty = dirty;
    if (!dirty && pendingInstall) {
        void (^install)(void) = pendingInstall;
        pendingInstall = nil;
        dispatch_async(dispatch_get_main_queue(), install);
    }
}
