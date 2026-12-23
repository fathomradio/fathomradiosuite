// Pictures for the APRS symbols, by what they stand for.

import {
  Ambulance, Anchor, Antenna, Bike, Building2, Bus, Caravan, Car, CircleParking, Cloud, CloudRain, CloudSun, Cross, Fish, Flag, Flame, Footprints, Hospital, House,
  Laptop, MapPin, Motorbike, Phone, Plane, RadioTower, Router, Sailboat, Satellite, School, Ship, Tent, Tornado, Tractor, TrainFront, TriangleAlert, Truck, Balloon, Helicopter, type LucideIcon,
} from "lucide-react"

const PICTURES: [RegExp, LucideIcon][] = [
  [/^(Car|Jeep|Van|Vehicle|Police|Special vehicle)/, Car],
  [/^(Truck stop|Truck|Heavy truck|Fire truck)/, Truck],
  [/^House/, House],
  [/^(Digipeater|Repeater|Mic-E repeater)/, RadioTower],
  [/^(Gateway|HF gateway|Node|Network node|TCP|Internet)/, Router],
  [/^(Weather station|Weather service)/, CloudSun],
  [/^(Rain|Sleet|Thunderstorm|Flooding)/, CloudRain],
  [/^(Tornado|Tropical storm|Predicted storm|Funnel|Wall cloud)/, Tornado],
  [/^(Cloudy|Haze|Smoke)/, Cloud],
  [/^Balloon/, Balloon],
  [/^Helicopter/, Helicopter],
  [/^(Small aircraft|Large aircraft|Aircraft|Glider)/, Plane],
  [/^Sailboat/, Sailboat],
  [/^(Boat|Coast guard)/, Ship],
  [/^(Canoe)/, Fish],
  [/^(Navigation buoy|Lighthouse)/, Anchor],
  [/^Bus/, Bus],
  [/^Bicycle/, Bike],
  [/^Motorcycle/, Motorbike],
  [/^(Person|Rover|Scouts)/, Footprints],
  [/^(Recreational)/, Caravan],
  [/^(Railroad)/, TrainFront],
  [/^Tractor/, Tractor],
  [/^(Campground|Park$)/, Tent],
  [/^Ambulance/, Ambulance],
  [/^Hospital/, Hospital],
  [/^(Aid station|Red Cross)/, Cross],
  [/^(Fire|Fire department)/, Flame],
  [/^(Emergency|Incident|Wreck|Weather advisory|Work zone)/, TriangleAlert],
  [/^Parking/, CircleParking],
  [/^(Satellite|Mobile satellite|Dish)/, Satellite],
  [/^(Phone|Handheld|Radio or device)/, Phone],
  [/^(Laptop|Computer user)/, Laptop],
  [/^School/, School],
  [/^(Hotel|Bank|Store|Church|Shelter|Restaurant|Post office|Pharmacy)/, Building2],
  [/^(Destination|Event)/, Flag],
  [/^(MARS|Traffic net|Skywarn|Direction finding|Amateur television|SSTV)/, Antenna],
]

/** The picture for a symbol's name. One without a picture is a plain mark. */
export function Picture({ name }: { name: string | null }) {
  const Icon = (name && PICTURES.find(([words]) => words.test(name))?.[1]) || MapPin
  return <Icon x={-7} y={-7} size={14} strokeWidth={2} aria-hidden />
}
