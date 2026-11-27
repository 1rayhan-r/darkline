#!/bin/sh
# Firefox enterprise policies for benchmark runs, in its macOS defaults domain (the app bundle stays
# untouched and signed): no first run, welcome, onboarding, default-browser check, telemetry,
# studies or updates. Undo with: defaults delete org.mozilla.firefox
set -eu
D=org.mozilla.firefox
defaults write $D EnterprisePoliciesEnabled -bool TRUE
defaults write $D DisableAppUpdate -bool TRUE
defaults write $D DisableTelemetry -bool TRUE
defaults write $D DisableFirefoxStudies -bool TRUE
defaults write $D DontCheckDefaultBrowser -bool TRUE
defaults write $D DisableProfileImport -bool TRUE
defaults write $D DisableDefaultBrowserAgent -bool TRUE
defaults write $D NoDefaultBookmarks -bool TRUE
defaults write $D OverrideFirstRunPage -string ""
defaults write $D OverridePostUpdatePage -string ""
defaults write $D UserMessaging -dict SkipOnboarding -bool TRUE WhatsNew -bool FALSE ExtensionRecommendations -bool FALSE FeatureRecommendations -bool FALSE UrlbarInterventions -bool FALSE MoreFromMozilla -bool FALSE
echo "Firefox policies set in $D"
