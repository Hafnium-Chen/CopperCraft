"""Generate the single latest-beta entry. The packaging job signs the XML afterward."""

import argparse
from datetime import datetime, timezone
from email.utils import format_datetime
from pathlib import Path
import plistlib
import xml.etree.ElementTree as ET

SPARKLE = "http://www.andymatuschak.org/xml-namespaces/sparkle"
ET.register_namespace("sparkle", SPARKLE)

parser = argparse.ArgumentParser()
parser.add_argument("plist", type=Path)
parser.add_argument("archive", type=Path)
parser.add_argument("url")
parser.add_argument("signature")
parser.add_argument("output", type=Path)
args = parser.parse_args()

with args.plist.open("rb") as plist:
    bundle = plistlib.load(plist)

rss = ET.Element("rss", version="2.0")
channel = ET.SubElement(rss, "channel")
ET.SubElement(channel, "title").text = "CopperCraft Beta"
ET.SubElement(channel, f"{{{SPARKLE}}}bundleIdentifier").text = bundle["CFBundleIdentifier"]
item = ET.SubElement(channel, "item")
version = bundle["CopperCraftBuildVersion"]
date_code = version.rsplit(".", 1)[0]
ET.SubElement(item, "title").text = f"CopperCraft Beta {date_code}"
ET.SubElement(item, f"{{{SPARKLE}}}version").text = bundle["CFBundleVersion"]
ET.SubElement(item, f"{{{SPARKLE}}}shortVersionString").text = date_code
ET.SubElement(item, f"{{{SPARKLE}}}minimumSystemVersion").text = bundle["LSMinimumSystemVersion"]
ET.SubElement(item, "pubDate").text = format_datetime(datetime.now(timezone.utc))
ET.SubElement(
    item, "enclosure",
    {
        "url": args.url,
        f"{{{SPARKLE}}}edSignature": args.signature,
        "length": str(args.archive.stat().st_size),
        "type": "application/octet-stream",
    },
)
ET.indent(rss)
ET.ElementTree(rss).write(args.output, encoding="utf-8", xml_declaration=True)
