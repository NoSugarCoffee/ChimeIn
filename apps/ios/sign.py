"""Derive minimal development entitlements from a matching installed profile."""
import datetime
import fnmatch
import hashlib
import plistlib
import sys

udid, fingerprint, plist = sys.argv[1:]
profile = plistlib.loads(sys.stdin.buffer.read())
with open(plist, "rb") as file:
    bundle_id = plistlib.load(file)["CFBundleIdentifier"]
team = profile["TeamIdentifier"][0]
app_id = profile["ApplicationIdentifierPrefix"][0] + "." + bundle_id
allowed = profile["Entitlements"]
if profile["ExpirationDate"] <= datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None):
    sys.exit("Expired provisioning profile")
if udid not in profile.get("ProvisionedDevices", []):
    sys.exit("This profile does not include the target iPhone")
if not allowed.get("get-task-allow") or not fnmatch.fnmatchcase(app_id, allowed["application-identifier"]):
    sys.exit("A matching iOS development profile is required")
if not any(hashlib.sha1(cert).hexdigest() == fingerprint.lower() for cert in profile["DeveloperCertificates"]):
    sys.exit("The profile does not include this signing identity")
group = profile["ApplicationIdentifierPrefix"][0] + ".com.chimein.ios.candidate"
if not any(fnmatch.fnmatchcase(group, g) for g in allowed.get("keychain-access-groups", [])):
    sys.exit("Profile does not support the candidate keychain group")
plistlib.dump({
    "keychain-access-groups": [app_id, group],
    "application-identifier": app_id,
    "com.apple.developer.team-identifier": team,
    "get-task-allow": True,
}, sys.stdout.buffer)
